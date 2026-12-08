import XCTest
import Foundation
import CoreAudio
import AVFAudio
@testable import DecodexNative

@MainActor
final class VoiceMediaHostTests: XCTestCase {
    private func event(_ host: VoiceMediaHost) throws -> [String: Any] {
        let pointer = try XCTUnwrap(host.poll())
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(String(cString: pointer).utf8)) as? [String: Any])
    }

    func testPassivePreparationCannotAuthorizeAnInputDevice() {
        let host = VoiceMediaHost(
            authorizationRequestForTesting: { _ in XCTFail("Preparation must not request permission") },
            deviceForTesting: { XCTFail("Preparation must not resolve an input device"); return 42 }
        )
        defer { host.close() }
        XCTAssertFalse(host.command(#"{"operation":"prepare","input":"Built-in"}"#))
        XCTAssertNil(host.poll())
    }

    func testPermissionSelectsNativeCaptureWithoutStartingAudioInTheHost() throws {
        for operation in ["dictate", "start"] {
            let host = VoiceMediaHost(authorizationRequestForTesting: { $0(true) }, deviceForTesting: { 42 })
            defer { host.close() }
            XCTAssertTrue(host.command("{\"operation\":\"\(operation)\"}"))
            let value = try event(host)
            XCTAssertEqual(value["type"] as? String, operation == "dictate" ? "dictation_authorized" : "voice_authorized")
            XCTAssertEqual(value["device"] as? Int, 42)
            XCTAssertNil(host.poll())
        }
    }

    func testCancelledOrSupersededPermissionCannotStartCapture() throws {
        var authorizations: [@MainActor (Bool) -> Void] = []
        let host = VoiceMediaHost(authorizationRequestForTesting: { authorizations.append($0) }, deviceForTesting: { 42 })
        defer { host.close() }
        XCTAssertTrue(host.command(#"{"operation":"dictate"}"#))
        XCTAssertTrue(host.command(#"{"operation":"stop"}"#))
        _ = host.poll()
        authorizations[0](true)
        XCTAssertNil(host.poll())
        XCTAssertTrue(host.command(#"{"operation":"dictate"}"#))
        XCTAssertTrue(host.command(#"{"operation":"start"}"#))
        authorizations[1](true)
        XCTAssertNil(host.poll())
        authorizations[2](true)
        XCTAssertEqual(try event(host)["type"] as? String, "voice_authorized")
    }

    func testAmbiguousMicrophonesCannotAuthorizeCapture() throws {
        let inputs: [(id: AudioDeviceID, name: String)] = [(41, "USB microphone"), (42, "USB microphone"), (43, "Built-in")]
        XCTAssertEqual(try MicrophoneDevice.namedInput("Built-in", in: inputs), 43)
        XCTAssertThrowsError(try MicrophoneDevice.namedInput("Missing", in: inputs))
        for operation in ["dictate", "start"] {
            let host = VoiceMediaHost(authorizationRequestForTesting: { $0(true) }, deviceForTesting: {
                try MicrophoneDevice.namedInput("USB microphone", in: inputs)
            })
            defer { host.close() }
            XCTAssertTrue(host.command("{\"operation\":\"\(operation)\"}"))
            let value = try event(host)
            XCTAssertEqual(value["type"] as? String, "error")
            XCTAssertNil(value["device"])
            XCTAssertNil(host.poll())
        }
    }

    func testVoiceProcessingEchoStreamsAreNotMicrophones() {
        XCTAssertFalse(MicrophoneDevice.hasCaptureInput(streams: [(0, kAudioStreamTerminalTypeSpeaker), (1, 0)]))
        XCTAssertFalse(MicrophoneDevice.hasCaptureInput(streams: [(0, kAudioStreamTerminalTypeHeadphones), (1, kAudioStreamTerminalTypeHeadphones)]))
        XCTAssertTrue(MicrophoneDevice.hasCaptureInput(streams: [(1, kAudioStreamTerminalTypeMicrophone), (0, kAudioStreamTerminalTypeHeadphones), (1, kAudioStreamTerminalTypeHeadphones)]))
        XCTAssertTrue(MicrophoneDevice.hasCaptureInput(streams: [(1, 0)]))
        XCTAssertTrue(MicrophoneDevice.hasCaptureInput(streams: [(1, 0x0201)]))
        XCTAssertFalse(MicrophoneDevice.hasCaptureInput(streams: [(1, 0), (nil, nil)]))
    }

    func testHardwareCatalogStaysStableAfterVoiceProcessingPreparation() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["DECODEX_TEST_AUDIO_HARDWARE"] == "1", "Requires local audio hardware; does not start recording")
        let before = Set(try MicrophoneDevice.inputs().map { $0.id })
        try XCTSkipIf(before.isEmpty, "No microphone is connected")
        let engine = AVAudioEngine()
        try engine.inputNode.setVoiceProcessingEnabled(true)
        defer { try? engine.inputNode.setVoiceProcessingEnabled(false) }
        XCTAssertEqual(Set(try MicrophoneDevice.inputs().map { $0.id }), before)
    }

    func testDefaultMicrophoneKeepsSystemRouting() throws {
        XCTAssertEqual(try MicrophoneDevice.device(named: ""), 0)
    }

    func testDeniedPermissionReportsFailure() throws {
        let host = VoiceMediaHost(authorizationRequestForTesting: { $0(false) }, deviceForTesting: { XCTFail("Denied permission must not resolve devices"); return 42 })
        defer { host.close() }
        XCTAssertTrue(host.command(#"{"operation":"dictate"}"#))
        XCTAssertEqual(try event(host)["type"] as? String, "error")
    }
}
