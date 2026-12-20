import Foundation

/// Identifies the network this Mac is on for sync (H7) without the Wi-Fi name, which macOS 14
/// only gives to apps with Location Services: the primary network card and its default
/// gateway's hardware address, read from the system configuration and the ARP table. The
/// observations go only to the core, which keeps keyed hashes of them on this Mac.
public enum NetworkIdentity {
    /// The system configuration key with the primary card and the default gateway.
    public static let globalIPv4Key = "State:/Network/Global/IPv4"

    /// The primary card and its router's IPv4 address from the value of `globalIPv4Key`.
    public static func primaryRoute(_ value: [String: Any]?) -> (interface: String, router: [UInt8]?)? {
        guard let interface = value?["PrimaryInterface"] as? String, !interface.isEmpty else { return nil }
        return (interface, (value?["Router"] as? String).flatMap(ipv4))
    }

    /// The four bytes of a dotted IPv4 address, or `nil`.
    public static func ipv4(_ text: String) -> [UInt8]? {
        let parts = text.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 4 else { return nil }
        let bytes = parts.compactMap { part -> UInt8? in
            guard !part.isEmpty, part.count <= 3, part.allSatisfy({ $0.isASCII && $0.isNumber }) else { return nil }
            return UInt8(part)
        }
        return bytes.count == 4 ? bytes : nil
    }

    /// The observation for the primary card: its gateway's address when the ARP table has it,
    /// `nil` otherwise (the core then cannot approve the network). Never a Wi-Fi name.
    public static func observation(route: (interface: String, router: [UInt8]?)?, arpTable: [UInt8]) -> [NetworkObservation] {
        guard let route else { return [] }
        let mac = route.router.flatMap { ARPTable.hardwareAddress(of: $0, in: arpTable) }
        return [NetworkObservation(interface: route.interface, ssid: nil, gatewayMac: mac.map { Data($0) })]
    }
}

/// Reads the routing table's link-layer entries as `sysctl` returns them for
/// `{CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO}`: each a route message header,
/// then the IPv4 address (`sockaddr_inarp`), then the hardware address (`sockaddr_dl`).
public enum ARPTable {
    /// `sizeof(struct rt_msghdr)`: 36 bytes of fields and 56 of `rt_metrics`.
    public static let headerSize = 92
    /// Offset of `rtm_addrs`, the bit mask of the addresses that follow.
    static let addressesOffset = 12
    /// `RTA_DST | RTA_GATEWAY`: the destination and the gateway follow the header.
    static let destinationAndGateway: UInt32 = 0x1 | 0x2
    static let familyInet: UInt8 = 2   // AF_INET
    static let familyLink: UInt8 = 18  // AF_LINK
    static let macLength = 6

    /// The 6-byte hardware address of `ipv4` in `table`, or `nil` when it has no complete entry.
    public static func hardwareAddress(of ipv4: [UInt8], in table: [UInt8]) -> [UInt8]? {
        var offset = 0
        while offset + headerSize <= table.count {
            let length = Int(u16(table, offset))
            guard length >= headerSize, offset + length <= table.count else { return nil }
            let message = Array(table[offset..<(offset + length)])
            if let mac = entry(message), mac.ip == ipv4 { return mac.hardware }
            offset += length
        }
        return nil
    }

    /// The IPv4 address and hardware address of one route message, when it has both.
    static func entry(_ message: [UInt8]) -> (ip: [UInt8], hardware: [UInt8])? {
        guard u32(message, addressesOffset) & destinationAndGateway == destinationAndGateway else { return nil }
        let inet = headerSize
        guard inet + 8 <= message.count, message[inet + 1] == familyInet else { return nil }
        let ip = Array(message[(inet + 4)..<(inet + 8)])
        let link = inet + rounded(Int(message[inet]))
        // sockaddr_dl: len, family, index (2), type, nlen, alen, slen, then the name and address.
        guard link + 8 <= message.count, message[link + 1] == familyLink else { return nil }
        let nameLength = Int(message[link + 5])
        let addressLength = Int(message[link + 6])
        let start = link + 8 + nameLength
        guard addressLength == macLength, start + macLength <= message.count else { return nil }
        let hardware = Array(message[start..<(start + macLength)])
        guard hardware.contains(where: { $0 != 0 }) else { return nil }
        return (ip, hardware)
    }

    /// Socket addresses in route messages are padded to 4 bytes (`ROUNDUP`); an empty one takes 4.
    static func rounded(_ length: Int) -> Int {
        length > 0 ? 1 + ((length - 1) | 3) : 4
    }

    private static func u16(_ bytes: [UInt8], _ at: Int) -> UInt16 {
        UInt16(bytes[at]) | UInt16(bytes[at + 1]) << 8
    }

    private static func u32(_ bytes: [UInt8], _ at: Int) -> UInt32 {
        guard at + 4 <= bytes.count else { return 0 }
        var value: UInt32 = 0
        for index in 0..<4 { value |= UInt32(bytes[at + index]) << UInt32(8 * index) }
        return value
    }
}
