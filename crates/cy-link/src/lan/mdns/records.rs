//! What this device announces and answers, and what it keeps of other devices' answers. Pure: time is passed
//! in and nothing here touches the network.
//!
//! A responder answers only questions about its own service type, instance and host, and each answer on a
//! card holds only that card's addresses. A browser keeps a bounded cache of one service type and reports an
//! instance once its SRV, TXT and addresses are known.

use std::net::IpAddr;

use super::wire::{Message, Name, Question, RData, Record, WireError, rtype};

/// The TTL of every record announced, in seconds.
pub const RECORD_TTL: u32 = 120;
/// The most instances a browser keeps.
const MAX_INSTANCES: usize = 32;
/// The most hosts a browser keeps.
const MAX_HOSTS: usize = 32;
/// The most addresses kept for one host.
const MAX_HOST_ADDRS: usize = 8;
/// The most key-value pairs kept from one TXT record.
const MAX_TXT: usize = 16;
/// An unchanged instance is reported again at most this often.
const REPORT_EVERY_MS: u64 = 1000;
const MS_PER_S: u64 = 1000;

/// One service this device announces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// Such as `_supercy._tcp.local.`.
    pub service_type: Name,
    /// The instance: a random label under the service type.
    pub instance: Name,
    /// The random host name under `local.`.
    pub host: Name,
    /// The port.
    pub port: u16,
    /// The TXT record.
    pub txt: Vec<(String, String)>,
}

impl Service {
    /// The service `label` of `service_type` on host `host` (both random labels).
    ///
    /// # Errors
    ///
    /// Returns [`WireError::BadName`] for names that do not fit.
    pub fn new(
        service_type: &str,
        label: &str,
        host: &str,
        port: u16,
        txt: Vec<(String, String)>,
    ) -> Result<Self, WireError> {
        let service_type = Name::parse(service_type)?;
        Ok(Self {
            instance: service_type.child(label)?,
            service_type,
            host: Name::parse("local")?.child(host)?,
            port,
            txt,
        })
    }

    /// The records announced on a card with `addrs`, valid for `ttl` seconds (0 says goodbye).
    #[must_use]
    pub fn records(&self, addrs: &[IpAddr], ttl: u32) -> Vec<Record> {
        let txt = self
            .txt
            .iter()
            .map(|(k, v)| format!("{k}={v}").into_bytes())
            .collect();
        let mut records = vec![
            Record {
                name: self.service_type.clone(),
                ttl,
                data: RData::Ptr(self.instance.clone()),
            },
            Record {
                name: self.instance.clone(),
                ttl,
                data: RData::Srv {
                    port: self.port,
                    target: self.host.clone(),
                },
            },
            Record {
                name: self.instance.clone(),
                ttl,
                data: RData::Txt(txt),
            },
        ];
        records.extend(addrs.iter().map(|addr| Record {
            name: self.host.clone(),
            ttl,
            data: match addr {
                IpAddr::V4(v4) => RData::A(*v4),
                IpAddr::V6(v6) => RData::Aaaa(*v6),
            },
        }));
        records
    }

    /// The unsolicited announcement (`ttl` [`RECORD_TTL`]) or goodbye (`ttl` 0) on a card with `addrs`.
    #[must_use]
    pub fn announcement(&self, addrs: &[IpAddr], ttl: u32) -> Message {
        Message {
            is_response: true,
            questions: Vec::new(),
            records: self.records(addrs, ttl),
        }
    }

    /// The answer to `query` on a card with `addrs`: everything about this service, when the query asks
    /// about its type, instance or host; `None` otherwise, and for responses.
    #[must_use]
    pub fn answer(&self, query: &Message, addrs: &[IpAddr]) -> Option<Message> {
        if query.is_response || !query.questions.iter().any(|q| self.is_asked(q)) {
            return None;
        }
        Some(self.announcement(addrs, RECORD_TTL))
    }

    fn is_asked(&self, question: &Question) -> bool {
        let wants = |kinds: &[u16]| question.qtype == rtype::ANY || kinds.contains(&question.qtype);
        (question.name == self.service_type && wants(&[rtype::PTR]))
            || (question.name == self.instance && wants(&[rtype::SRV, rtype::TXT]))
            || (question.name == self.host && wants(&[rtype::A, rtype::AAAA]))
    }
}

/// The question a browser multicasts.
#[must_use]
pub fn query(service_type: &Name) -> Message {
    Message {
        is_response: false,
        questions: vec![Question {
            name: service_type.clone(),
            qtype: rtype::PTR,
        }],
        records: Vec::new(),
    }
}

/// An instance whose SRV, TXT and addresses are all known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The instance's full name, such as `s-3f9a2c41d07e._supercy._tcp.local.`.
    pub instance: String,
    /// Its TXT record.
    pub txt: Vec<(String, String)>,
    /// Its host's addresses, with the card index as the scope of IPv6 link-local ones.
    pub addrs: Vec<(IpAddr, Option<u32>)>,
    /// Its port.
    pub port: u16,
}

#[derive(Debug, Clone)]
struct Instance {
    name: Name,
    srv: Option<(u16, Name)>,
    txt: Option<Vec<(String, String)>>,
    expires_ms: u64,
    reported: Option<(Resolved, u64)>,
}

#[derive(Debug, Clone)]
struct Host {
    name: Name,
    addrs: Vec<(IpAddr, Option<u32>, u64)>,
}

/// What a browser knows of one service type.
#[derive(Debug, Clone)]
pub struct Cache {
    service_type: Name,
    instances: Vec<Instance>,
    hosts: Vec<Host>,
}

impl Cache {
    /// An empty cache for `service_type`.
    #[must_use]
    pub fn new(service_type: Name) -> Self {
        Self {
            service_type,
            instances: Vec::new(),
            hosts: Vec::new(),
        }
    }

    /// The service type browsed.
    #[must_use]
    pub fn service_type(&self) -> &Name {
        &self.service_type
    }

    /// Takes in a response that arrived on card `if_index` at `now_ms`; returns the instances it completed or
    /// changed, and those due to be reported again.
    pub fn absorb(&mut self, message: &Message, if_index: u32, now_ms: u64) -> Vec<Resolved> {
        if !message.is_response {
            return Vec::new();
        }
        self.expire(now_ms);
        let mut touched: Vec<Name> = Vec::new();
        for record in &message.records {
            if let Some(name) = self.take_service_record(record, now_ms) {
                touched.push(name);
            }
        }
        for record in &message.records {
            self.take_address(record, if_index, now_ms);
        }
        let hosts_touched: Vec<Name> = message
            .records
            .iter()
            .filter(|r| matches!(r.data, RData::A(_) | RData::Aaaa(_)))
            .map(|r| r.name.clone())
            .collect();
        let mut out = Vec::new();
        for index in 0..self.instances.len() {
            let is_touched = touched.contains(&self.instances[index].name)
                || self.instances[index]
                    .srv
                    .as_ref()
                    .is_some_and(|(_, host)| hosts_touched.contains(host));
            if is_touched && let Some(resolved) = self.report(index, now_ms) {
                out.push(resolved);
            }
        }
        out
    }

    /// The instance a PTR, SRV or TXT record names, after taking it in.
    fn take_service_record(&mut self, record: &Record, now_ms: u64) -> Option<Name> {
        let instance = match &record.data {
            RData::Ptr(instance) if record.name == self.service_type => instance.clone(),
            RData::Srv { .. } | RData::Txt(_) => record.name.clone(),
            _ => return None,
        };
        if !self.is_our_instance(&instance) {
            return None;
        }
        if record.ttl == 0 {
            if matches!(record.data, RData::Ptr(_)) {
                self.instances.retain(|i| i.name != instance);
            }
            return None;
        }
        let expires_ms = now_ms.saturating_add(u64::from(record.ttl).saturating_mul(MS_PER_S));
        let entry = self.instance_mut(&instance, now_ms);
        entry.expires_ms = entry.expires_ms.max(expires_ms);
        match &record.data {
            RData::Srv { port, target } => entry.srv = Some((*port, target.clone())),
            RData::Txt(strings) => entry.txt = Some(txt_pairs(strings)),
            _ => {}
        }
        Some(instance)
    }

    /// Keeps an address record of a host an instance points to.
    fn take_address(&mut self, record: &Record, if_index: u32, now_ms: u64) {
        let (addr, scope) = match record.data {
            RData::A(v4) => (IpAddr::V4(v4), None),
            RData::Aaaa(v6) => {
                let link_local = v6.segments()[0] & 0xffc0 == 0xfe80;
                (IpAddr::V6(v6), link_local.then_some(if_index))
            }
            _ => return,
        };
        let is_wanted = self
            .instances
            .iter()
            .any(|i| i.srv.as_ref().is_some_and(|(_, host)| *host == record.name));
        if !is_wanted {
            return;
        }
        let position = match self.hosts.iter().position(|h| h.name == record.name) {
            Some(position) => position,
            None => {
                if self.hosts.len() >= MAX_HOSTS {
                    self.hosts.remove(0);
                }
                self.hosts.push(Host {
                    name: record.name.clone(),
                    addrs: Vec::new(),
                });
                self.hosts.len() - 1
            }
        };
        let host = &mut self.hosts[position];
        host.addrs.retain(|(known, _, _)| *known != addr);
        if record.ttl == 0 {
            return;
        }
        if host.addrs.len() >= MAX_HOST_ADDRS {
            host.addrs.remove(0);
        }
        let expires_ms = now_ms.saturating_add(u64::from(record.ttl).saturating_mul(MS_PER_S));
        host.addrs.push((addr, scope, expires_ms));
    }

    fn instance_mut(&mut self, name: &Name, now_ms: u64) -> &mut Instance {
        if let Some(position) = self.instances.iter().position(|i| i.name == *name) {
            return &mut self.instances[position];
        }
        if self.instances.len() >= MAX_INSTANCES {
            self.instances.remove(0);
        }
        self.instances.push(Instance {
            name: name.clone(),
            srv: None,
            txt: None,
            expires_ms: now_ms,
            reported: None,
        });
        let last = self.instances.len() - 1;
        &mut self.instances[last]
    }

    /// An instance of the browsed type whose label is a plain random label.
    fn is_our_instance(&self, instance: &Name) -> bool {
        instance.split_first().is_some_and(|(label, rest)| {
            rest == self.service_type
                && label
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        })
    }

    fn expire(&mut self, now_ms: u64) {
        self.instances.retain(|i| i.expires_ms > now_ms);
        for host in &mut self.hosts {
            host.addrs.retain(|(_, _, expires)| *expires > now_ms);
        }
        self.hosts.retain(|h| !h.addrs.is_empty());
    }

    fn report(&mut self, index: usize, now_ms: u64) -> Option<Resolved> {
        let instance = &self.instances[index];
        let (port, target) = instance.srv.clone()?;
        let txt = instance.txt.clone()?;
        let host = self.hosts.iter().find(|h| h.name == target)?;
        let mut addrs: Vec<(IpAddr, Option<u32>)> =
            host.addrs.iter().map(|(a, s, _)| (*a, *s)).collect();
        addrs.sort();
        let resolved = Resolved {
            instance: instance.name.to_text(),
            txt,
            addrs,
            port,
        };
        let is_due = match &instance.reported {
            Some((last, at)) => *last != resolved || now_ms >= at.saturating_add(REPORT_EVERY_MS),
            None => true,
        };
        if !is_due {
            return None;
        }
        self.instances[index].reported = Some((resolved.clone(), now_ms));
        Some(resolved)
    }
}

/// `key=value` strings as pairs; strings that are not UTF-8 are dropped.
fn txt_pairs(strings: &[Vec<u8>]) -> Vec<(String, String)> {
    strings
        .iter()
        .filter_map(|s| std::str::from_utf8(s).ok())
        .take(MAX_TXT)
        .map(|s| {
            let (k, v) = s.split_once('=').unwrap_or((s, ""));
            (k.to_owned(), v.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests;
