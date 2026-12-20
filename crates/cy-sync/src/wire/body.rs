//! CBOR of signed operations, their bodies and representations.

use ciborium::Value;
use cy_link::DeviceId;
use cy_model::{ImageFormat, Representation};

use super::DecodeError;
use super::value::{
    Fields, array, boolean, fixed, hlc, hlc_value, id_value, int, item_id, secret_bytes,
    secret_text, secret_text_value, small, text, uint,
};
use crate::limits::{MAX_FILE_NAMES, MAX_REPS};
use crate::op::{OpBody, OpKind, SignedOp};

const OP_AUTHOR: u64 = 1;
const OP_SEQ: u64 = 2;
const OP_BODY: u64 = 3;
const OP_SIGNATURE: u64 = 4;

const KIND: u64 = 0;
const BODY_ID: u64 = 1;
const BODY_STAMP: u64 = 2;
const BODY_EXTRA: u64 = 3;

const KIND_PUSH: u64 = 1;
const KIND_TOUCH: u64 = 2;
const KIND_DELETE: u64 = 3;
const KIND_CLEAR: u64 = 4;
const KIND_PIN: u64 = 5;
const KIND_REDIRECT: u64 = 6;

const REP_A: u64 = 1;
const REP_B: u64 = 2;
const REP_C: u64 = 3;
const REP_D: u64 = 4;

const REP_TEXT: u64 = 1;
const REP_RICH: u64 = 2;
const REP_URL: u64 = 3;
const REP_IMAGE: u64 = 4;
const REP_FILES: u64 = 5;

const FORMAT_PNG: u64 = 1;
const FORMAT_JPEG: u64 = 2;
const FORMAT_TIFF: u64 = 3;
const FORMAT_GIF: u64 = 4;

pub fn op_value(op: &SignedOp) -> Value {
    Value::Map(vec![
        (int(OP_AUTHOR), Value::Bytes(op.author.0.to_vec())),
        (int(OP_SEQ), int(op.seq)),
        (int(OP_BODY), body_value(&op.body)),
        (int(OP_SIGNATURE), Value::Bytes(op.signature.to_vec())),
    ])
}

pub fn op_from_value(value: Value) -> Result<SignedOp, DecodeError> {
    let mut fields = Fields::read(value, &[OP_AUTHOR, OP_SEQ, OP_BODY, OP_SIGNATURE], &[])?;
    Ok(SignedOp {
        author: DeviceId(fixed(&fields.take(OP_AUTHOR)?)?),
        seq: uint(&fields.take(OP_SEQ)?)?,
        body: body_from_value(fields.take(OP_BODY)?)?,
        signature: fixed(&fields.take(OP_SIGNATURE)?)?,
    })
}

const fn kind_code(kind: OpKind) -> u64 {
    match kind {
        OpKind::Push => KIND_PUSH,
        OpKind::Touch => KIND_TOUCH,
        OpKind::Delete => KIND_DELETE,
        OpKind::Clear => KIND_CLEAR,
        OpKind::Pin => KIND_PIN,
        OpKind::Redirect => KIND_REDIRECT,
    }
}

pub fn body_value(body: &OpBody) -> Value {
    let mut pairs = vec![
        (int(KIND), int(kind_code(body.kind()))),
        (int(BODY_STAMP), hlc_value(body.stamp())),
    ];
    match body {
        OpBody::Push { id, reps, .. } => {
            pairs.push((int(BODY_ID), id_value(*id)));
            let reps = reps.iter().map(rep_value).collect();
            pairs.push((int(BODY_EXTRA), Value::Array(reps)));
        }
        OpBody::Touch { id, .. } | OpBody::Delete { id, .. } => {
            pairs.push((int(BODY_ID), id_value(*id)));
        }
        OpBody::Clear { .. } => {}
        OpBody::Pin { id, pinned, .. } => {
            pairs.push((int(BODY_ID), id_value(*id)));
            pairs.push((int(BODY_EXTRA), Value::Bool(*pinned)));
        }
        OpBody::Redirect { from, to, .. } => {
            pairs.push((int(BODY_ID), id_value(*from)));
            pairs.push((int(BODY_EXTRA), id_value(*to)));
        }
    }
    Value::Map(pairs)
}

fn body_from_value(value: Value) -> Result<OpBody, DecodeError> {
    let mut fields = Fields::read(value, &[KIND, BODY_STAMP], &[BODY_ID, BODY_EXTRA])?;
    let kind = uint(&fields.take(KIND)?)?;
    let stamp = hlc(fields.take(BODY_STAMP)?)?;
    let id = fields.take_optional(BODY_ID);
    let extra = fields.take_optional(BODY_EXTRA);
    let body = match (kind, id, extra) {
        (KIND_PUSH, Some(id), Some(reps)) => OpBody::Push {
            id: item_id(&id)?,
            last_used: stamp,
            reps: array(reps, MAX_REPS)?
                .into_iter()
                .map(rep_from_value)
                .collect::<Result<_, _>>()?,
        },
        (KIND_TOUCH, Some(id), None) => OpBody::Touch {
            id: item_id(&id)?,
            last_used: stamp,
        },
        (KIND_DELETE, Some(id), None) => OpBody::Delete {
            id: item_id(&id)?,
            at: stamp,
        },
        (KIND_CLEAR, None, None) => OpBody::Clear { watermark: stamp },
        (KIND_PIN, Some(id), Some(pinned)) => OpBody::Pin {
            id: item_id(&id)?,
            pinned: boolean(&pinned)?,
            at: stamp,
        },
        (KIND_REDIRECT, Some(from), Some(to)) => OpBody::Redirect {
            from: item_id(&from)?,
            to: item_id(&to)?,
            at: stamp,
        },
        _ => return Err(DecodeError::Malformed),
    };
    Ok(body)
}

const fn format_code(format: ImageFormat) -> u64 {
    match format {
        ImageFormat::Png => FORMAT_PNG,
        ImageFormat::Jpeg => FORMAT_JPEG,
        ImageFormat::Tiff => FORMAT_TIFF,
        ImageFormat::Gif => FORMAT_GIF,
    }
}

const fn format_from_code(code: u64) -> Option<ImageFormat> {
    match code {
        FORMAT_PNG => Some(ImageFormat::Png),
        FORMAT_JPEG => Some(ImageFormat::Jpeg),
        FORMAT_TIFF => Some(ImageFormat::Tiff),
        FORMAT_GIF => Some(ImageFormat::Gif),
        _ => None,
    }
}

fn rep_value(rep: &Representation) -> Value {
    let field = |key: u64, value: Value| (int(key), value);
    let pairs = match rep {
        Representation::PlainText(text) => vec![
            field(KIND, int(REP_TEXT)),
            field(REP_A, secret_text_value(text)),
        ],
        Representation::RichText { rtf, html, plain } => {
            let mut pairs = vec![
                field(KIND, int(REP_RICH)),
                field(REP_A, secret_text_value(plain)),
            ];
            if let Some(rtf) = rtf {
                pairs.push(field(REP_B, Value::Bytes(rtf.expose().to_vec())));
            }
            if let Some(html) = html {
                pairs.push(field(REP_C, secret_text_value(html)));
            }
            pairs
        }
        Representation::Url { url, title } => {
            let mut pairs = vec![
                field(KIND, int(REP_URL)),
                field(REP_A, secret_text_value(url)),
            ];
            if let Some(title) = title {
                pairs.push(field(REP_B, secret_text_value(title)));
            }
            pairs
        }
        Representation::Image {
            format,
            width,
            height,
            bytes,
        } => vec![
            field(KIND, int(REP_IMAGE)),
            field(REP_A, int(format_code(*format))),
            field(REP_B, int(u64::from(*width))),
            field(REP_C, int(u64::from(*height))),
            field(REP_D, Value::Bytes(bytes.expose().to_vec())),
        ],
        Representation::FileRef { names } => vec![
            field(KIND, int(REP_FILES)),
            field(
                REP_A,
                Value::Array(names.iter().map(|name| Value::Text(name.clone())).collect()),
            ),
        ],
    };
    Value::Map(pairs)
}

fn rep_from_value(value: Value) -> Result<Representation, DecodeError> {
    let mut fields = Fields::read(value, &[KIND, REP_A], &[REP_B, REP_C, REP_D])?;
    let code = uint(&fields.take(KIND)?)?;
    let main = fields.take(REP_A)?;
    let second = fields.take_optional(REP_B);
    let third = fields.take_optional(REP_C);
    let fourth = fields.take_optional(REP_D);
    let rep = match (code, second, third, fourth) {
        (REP_TEXT, None, None, None) => Representation::PlainText(secret_text(main)?),
        (REP_RICH, rtf, html, None) => Representation::RichText {
            rtf: rtf.map(secret_bytes).transpose()?,
            html: html.map(secret_text).transpose()?,
            plain: secret_text(main)?,
        },
        (REP_URL, title, None, None) => Representation::Url {
            url: secret_text(main)?,
            title: title.map(secret_text).transpose()?,
        },
        (REP_IMAGE, Some(width), Some(height), Some(image)) => Representation::Image {
            format: format_from_code(uint(&main)?).ok_or(DecodeError::Malformed)?,
            width: small(&width)?,
            height: small(&height)?,
            bytes: secret_bytes(image)?,
        },
        (REP_FILES, None, None, None) => Representation::FileRef {
            names: array(main, MAX_FILE_NAMES)?
                .into_iter()
                .map(text)
                .collect::<Result<_, _>>()?,
        },
        _ => return Err(DecodeError::Malformed),
    };
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_codes_are_refused() {
        let rep = Value::Map(vec![(int(KIND), int(99)), (int(REP_A), int(1))]);
        let image = Value::Map(vec![
            (int(KIND), int(REP_IMAGE)),
            (int(REP_A), int(99)),
            (int(REP_B), int(1)),
            (int(REP_C), int(1)),
            (int(REP_D), Value::Bytes(vec![1])),
        ]);
        let body = Value::Map(vec![
            (int(KIND), int(99)),
            (
                int(BODY_STAMP),
                hlc_value(cy_model::Hlc::new(1, 0, cy_model::DeviceTag([1; 8]))),
            ),
        ]);

        assert_eq!(rep_from_value(rep), Err(DecodeError::Malformed));
        assert_eq!(rep_from_value(image), Err(DecodeError::Malformed));
        assert_eq!(body_from_value(body), Err(DecodeError::Malformed));
    }
}
