//! Conversions of the sync records.

use super::*;

#[test]
fn device_ids_round_trip_as_hex() {
    let id = DeviceId([0xab; 32]);
    let hex = device_hex(id);
    assert_eq!(hex.len(), 64);
    assert_eq!(parse_device(&hex).ok(), Some(id));
    assert!(parse_device("ab").is_err());
    assert!(parse_device(&"zz".repeat(32)).is_err());
    assert!(parse_device(&"é".repeat(32)).is_err());
}

#[test]
fn observations_are_checked_and_never_shown() {
    let good = NetworkObservation {
        interface: "en0".into(),
        ssid: Some(b"Demo-Net".to_vec()),
        gateway_mac: Some(vec![2, 0, 0, 0, 0, 1]),
    };
    assert!(good.to_link().is_ok());
    assert!(!format!("{good:?}").contains("Demo-Net"));
    let bad_mac = NetworkObservation {
        gateway_mac: Some(vec![1, 2, 3]),
        ..good.clone()
    };
    assert!(matches!(
        bad_mac.to_link(),
        Err(SupercyError::InvalidNetwork { .. })
    ));
    let long = NetworkObservation {
        ssid: Some(vec![b'a'; 33]),
        ..good.clone()
    };
    assert!(long.to_link().is_err());
    let nameless = NetworkObservation {
        interface: String::new(),
        ..good
    };
    assert!(nameless.to_link().is_err());
    let status = NetworkStatus {
        interface: "en0".into(),
        ssid: Some(b"Demo-Net".to_vec()),
        can_approve: true,
        approved: false,
    };
    assert!(!format!("{status:?}").contains("Demo-Net"));
}

#[test]
fn platforms_and_pause_reasons_map() {
    assert_eq!(DevicePlatform::from(Platform::MacOs), DevicePlatform::MacOs);
    assert_eq!(
        DevicePlatform::from(Platform::Windows),
        DevicePlatform::Windows
    );
    assert_eq!(DevicePlatform::from(Platform::Linux), DevicePlatform::Linux);
    assert_eq!(DevicePlatform::from(Platform::Ios), DevicePlatform::Ios);
    assert_eq!(
        DevicePlatform::from(Platform::Android),
        DevicePlatform::Android
    );
    assert_eq!(
        DevicePlatform::from(Platform::Other(9)),
        DevicePlatform::Other
    );
    assert_eq!(
        PeerPauseReason::from(PauseReason::ManyDeletes),
        PeerPauseReason::ManyDeletes
    );
    assert_eq!(
        PeerPauseReason::from(PauseReason::EvictsLocalHistory),
        PeerPauseReason::EvictsLocalHistory
    );
}
