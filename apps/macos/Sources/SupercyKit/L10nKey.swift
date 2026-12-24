import Foundation

/// Every interface text in English and Simplified Chinese. A test checks both are complete.
public enum L10nKey: String, CaseIterable {
    case appName, searchPlaceholder, emptyHistory, noMatches, openHistory, pauseRecording
    case pauseFifteenMinutes, pauseOneHour, pauseUntilResumed, resumeRecording, ignoreNextCopy
    case settings, quit, clearHistory, delete, copyOnly
    case copiedFrom, copies, firstCopied, lastUsed, size, sensitiveUntil, truncated
    case tabGeneral, tabStorage, tabIgnore, tabAppearance, tabPermissions, tabAbout
    case launchAtLogin, historyShortcut, recordShortcut, pressShortcut, pasteAutomatically
    case pastePlainByDefault, popupPosition, popupCursor, popupMenuIcon, popupCenter, popupLast
    case language, languageSystem, languageChinese, languageEnglish, searchMode, searchFuzzy
    case searchExact, searchRegex, searchMixed, sortOrder, sortLastUsed, sortFirstCopied
    case sortCopyCount, pinPosition, pinTop, pinBottom, maxItems, recordText, recordImages
    case recordFiles, detectSensitive, sensitiveMinutes, clearOnQuit, ignoredApps, allowListMode
    case allowedApps, ignoredTypes, ignorePatterns, add, remove, invalidPattern, showMenuIcon
    case showRecentInMenuBar, showSpecialChars, visibleItems, imagePreviewHeight, pollInterval
    case accessibility, accessibilityGranted, accessibilityMissing, openSystemSettings
    case accessibilityExplanation, needsAccessibilityTitle, version, coreVersion, privacyNote
    case keyHints, paused, kindText, kindRichText, kindLink, kindImage, kindFiles, invalidRegex
    case menuIcon, iconSupercy, iconPaperclip, iconScissors, iconStack, trialMode
    case pinnedItems, exportPins, importPins, exportPinsNote, pinsExported, pinsAdded, pinsPinnedExisting
    case pinsAlreadyPinned, pinsSkipped
    case captureShortcut, captureScreen, captureDelayed, captureInSeconds, repeatLastRegion, copy, save
    case pinToScreen, cancel, closePin, closeAllPins, pinsClickThrough, actualSize, opacity
    case screenRecording, screenRecordingExplanation, needsScreenRecordingTitle, captureFailed, saveFailed
    case captureHint, colorHint, copyText, noTextFound
    case annotate, editorTitle, undo, redo, discardChangesTitle, discard, keepEditing, exportFailed
    case editorOpenFailed
    case toolSelect, toolRectangle, toolEllipse, toolLine, toolArrow, toolPen, toolHighlighter, toolText
    case toolStep, toolMosaic, toolBlur, toolEraser, toolCrop, color, lineWidth, textSize
    case sourceScreenshot, sourceAnnotation, keepAsNewItem, editHints
    case checkForUpdates, upToDate, updateAvailable, updateAvailableDetail, openReleasePage, noReleaseYet
    case updateCheckFailed, rotateRight, rotateLeft
    case historySource, newGroup, renameGroup, deleteGroup, groupName, deleteGroupConfirm, snippetTitle
    case addedToGroup, snippetEditHints, noSnippets, snippetKeyHints, snippetNeedsGroup
    case captureDefault, restorePins, restorePinsNote, titleLength, shortcutUnavailable, hideDesktopIcons
    // Sync (L10n+Sync.swift)
    case tabDevices, syncIntro, syncEnabled, syncPause, syncWriteToClipboard, syncWriteRisk, syncClear
    case syncTurnOnHint, currentNetwork, noNetwork, networkApproved, networkNotApproved, networkUnidentified
    case approveNetwork, forgetNetwork, forgetAllNetworks, devices, addDevice, joinDevice, thisDevice, online
    case notSeenYet, lastSeen, justNow, minutesAgo, hoursAgo, daysAgo, joinedOn, foundedGroup, addedBy
    case anotherDevice, unnamedDevice, otherPlatform, quarantinedNote, confirmDevice, pausedManyDeletes
    case pausedEvicts, resumeDevice, removeDeviceConfirm, removeDeviceDetail, deviceName, rename
    case deviceNameInvalid, recentlyDeleted, deletedOn, restorableUntil, restore, leaveSync, leaveSyncConfirm
    case leaveSyncDetail, syncNotSetUp, syncStateOff, syncStatePaused, syncStateRemoved, syncStateNoNetwork
    case syncStateRunning, menuSyncOn, menuSyncPaused, menuSyncOff, pairingAddTitle, pairingJoinTitle
    case pairingShowCode, pairingCode, pairingClosesIn, qrCode, pairingPeerConnected, pairingWrongCodes
    case pairingCodeField, join, pairingConnecting, pairingCheckTitle, pairingCheckNote, pairingCheckCode
    case fingerprint, theyMatch, theyDontMatch, pairingWaitingOther, pairingChoose, pairingPaired
    case pairingPairedNote, pairingEnded, done, pairingExpired, pairingTooManyWrongCodes, pairingWrongCode
    case pairingMismatch, pairingConfirmTimeout, pairingTimeout, pairingBusy, pairingUnreachable
    case pairingSeveralWindows, pairingDeviceRemoved, pairingAlreadyMember, pairingGroupFull
    case pairingVersionMismatch, pairingWrongDevice, pairingCancelled, pairingFailed, deviceJoinedTitle
    case devicePausedTitle, removedFromSyncTitle, removedFromSyncDetail, openDevices, pairingWindowCode
    case pairingOtherRefused, syncKeyExhausted, syncKeyFailed
}
