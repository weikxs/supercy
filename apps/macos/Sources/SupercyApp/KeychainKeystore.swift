import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

/// The data key in the login keychain.
final class KeychainKeystore: Keystore, @unchecked Sendable {
    private let service = "io.github.weikxs.Supercy"

    private func query(_ account: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account]
    }

    func read(account: String) throws -> Data? {
        var request = query(account)
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        switch status {
        case errSecSuccess: return result as? Data
        case errSecItemNotFound: return nil
        case errSecAuthFailed, errSecUserCanceled, errSecInteractionNotAllowed: throw KeystoreError.Denied
        default: throw KeystoreError.Unavailable(message: "keychain status \(status)")
        }
    }

    func write(account: String, secret: Data) throws {
        let update = SecItemUpdate(query(account) as CFDictionary, [kSecValueData as String: secret] as CFDictionary)
        if update == errSecSuccess { return }
        var add = query(account)
        add[kSecValueData as String] = secret
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(add as CFDictionary, nil)
        guard status == errSecSuccess else { throw KeystoreError.Unavailable(message: "keychain status \(status)") }
    }

    func delete(account: String) throws {
        let status = SecItemDelete(query(account) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw KeystoreError.Unavailable(message: "keychain status \(status)")
        }
    }
}
