import XCTest

final class NetworkIdentityTests: XCTestCase {
    /// A demo gateway (documentation range) and a locally administered demo hardware address.
    private let router: [UInt8] = [192, 0, 2, 1]
    private let routerMac: [UInt8] = [0x02, 0x00, 0x5E, 0x10, 0x00, 0x01]

    /// One route message as `sysctl(NET_RT_FLAGS, RTF_LLINFO)` returns it: the header, the IPv4
    /// address and the link-layer address on card `en0`.
    private func message(ip: [UInt8], mac: [UInt8], addresses: UInt8 = 0x3) -> [UInt8] {
        var inet = [UInt8](repeating: 0, count: 16)
        inet[0] = 16
        inet[1] = 2 // AF_INET
        inet.replaceSubrange(4..<8, with: ip)
        let name = Array("en0".utf8)
        var link: [UInt8] = [0, 18, 4, 0, 6, UInt8(name.count), UInt8(mac.count), 0] + name + mac
        link[0] = UInt8(link.count)
        while link.count % 4 != 0 { link.append(0) }
        var header = [UInt8](repeating: 0, count: ARPTable.headerSize)
        let length = header.count + inet.count + link.count
        header[0] = UInt8(length & 0xFF)
        header[1] = UInt8(length >> 8)
        header[12] = addresses
        return header + inet + link
    }

    func testTheGatewaysHardwareAddressIsFoundAmongOtherEntries() {
        let table = message(ip: [192, 0, 2, 7], mac: [0x02, 0, 0, 0, 0, 0x07]) + message(ip: router, mac: routerMac)

        XCTAssertEqual(ARPTable.hardwareAddress(of: router, in: table), routerMac)
        XCTAssertEqual(ARPTable.hardwareAddress(of: [192, 0, 2, 7], in: table), [0x02, 0, 0, 0, 0, 0x07])
    }

    func testIncompleteOrMissingEntriesGiveNothing() {
        XCTAssertNil(ARPTable.hardwareAddress(of: router, in: message(ip: router, mac: [])))
        XCTAssertNil(ARPTable.hardwareAddress(of: router, in: message(ip: router, mac: [0, 0, 0, 0, 0, 0])))
        XCTAssertNil(ARPTable.hardwareAddress(of: router, in: message(ip: router, mac: routerMac, addresses: 0x1)))
        XCTAssertNil(ARPTable.hardwareAddress(of: [198, 51, 100, 1], in: message(ip: router, mac: routerMac)))
        XCTAssertNil(ARPTable.hardwareAddress(of: router, in: Array(message(ip: router, mac: routerMac).prefix(100))))
        XCTAssertNil(ARPTable.hardwareAddress(of: router, in: []))
    }

    func testSocketAddressesArePaddedToFourBytes() {
        XCTAssertEqual(ARPTable.rounded(0), 4)
        XCTAssertEqual(ARPTable.rounded(16), 16)
        XCTAssertEqual(ARPTable.rounded(17), 20)
    }

    func testThePrimaryRouteComesFromTheSystemConfiguration() throws {
        let route = try XCTUnwrap(NetworkIdentity.primaryRoute(["PrimaryInterface": "en0", "Router": "192.0.2.1"]))
        XCTAssertEqual(route.interface, "en0")
        XCTAssertEqual(route.router, router)
        XCTAssertNil(NetworkIdentity.primaryRoute(["Router": "192.0.2.1"]))
        XCTAssertNil(NetworkIdentity.primaryRoute(nil))
        XCTAssertNil(NetworkIdentity.primaryRoute(["PrimaryInterface": "en0", "Router": "fe80::1"])?.router)
    }

    func testOnlyDottedIPv4AddressesAreRead() {
        XCTAssertEqual(NetworkIdentity.ipv4("198.51.100.254"), [198, 51, 100, 254])
        XCTAssertNil(NetworkIdentity.ipv4("198.51.100"))
        XCTAssertNil(NetworkIdentity.ipv4("198.51.100.256"))
        XCTAssertNil(NetworkIdentity.ipv4("198.51..1"))
        XCTAssertNil(NetworkIdentity.ipv4("198.51.100.+1"))
    }

    func testTheObservationNeverHasAWiFiNameAndLacksTheGatewayWhenUnknown() {
        let table = message(ip: router, mac: routerMac)

        XCTAssertEqual(NetworkIdentity.observation(route: ("en0", router), arpTable: table),
                       [NetworkObservation(interface: "en0", ssid: nil, gatewayMac: Data(routerMac))])
        XCTAssertEqual(NetworkIdentity.observation(route: ("en0", nil), arpTable: table),
                       [NetworkObservation(interface: "en0", ssid: nil, gatewayMac: nil)])
        XCTAssertEqual(NetworkIdentity.observation(route: nil, arpTable: table), [])
    }
}
