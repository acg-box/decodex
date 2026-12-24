// Observe only the isolated benchmark window. No image leaves the callback.
import Cocoa
import CoreMedia
import ScreenCaptureKit

private func fail(_ message: String) -> Never {
	FileHandle.standardError.write(Data("Motion probe failed. \(message)\n".utf8))
	exit(1)
}

private final class Observer: NSObject, SCStreamOutput, @unchecked Sendable {
	// Only the stream queue accesses the previous value and the samples.
	let queue = DispatchQueue(label: "Decodex benchmark")
	var samples: [[Int64]] = []
	private var previous: UInt64?
	private let epoch = Date().timeIntervalSince1970 - CMClockGetTime(CMClockGetHostTimeClock()).seconds

	func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
		guard type == .screen, let image = buffer.imageBuffer,
			let info = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false)
				as? [[SCStreamFrameInfo: Any]],
			info.first?[.status] as? Int == SCFrameStatus.complete.rawValue,
			CVPixelBufferGetWidth(image) == 1_280, CVPixelBufferGetHeight(image) == 850,
			CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess
		else { return }
		defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
		guard let base = CVPixelBufferGetBaseAddress(image) else { return }

		// Sample the transcript interior. Exclude the sidebar, title, editor and pointer.
		var value: UInt64 = 14_695_981_039_346_656_037
		for y in stride(from: 118, to: 492, by: 5) {
			let row = base.advanced(by: y * CVPixelBufferGetBytesPerRow(image)).assumingMemoryBound(to: UInt32.self)
			for x in stride(from: 395, to: 1_045, by: 6) {
				value = (value ^ UInt64(row[x] & 0x00fcfcfc)) &* 1_099_511_628_211
			}
		}
		let time = Int64((epoch + buffer.presentationTimeStamp.seconds) * 1_000_000)
		samples.append([time, previous != nil && value != previous ? 1 : 0])
		previous = value
	}
}

@main
private enum MotionProbe {
	static func main() async {
		guard CommandLine.arguments.count == 2,
			let bundle = Bundle(path: CommandLine.arguments[1]),
			let id = bundle.bundleIdentifier, id.hasPrefix("box.acg.decodex-benchmark-"),
			let binary = bundle.executableURL
		else { fail("Expected a private benchmark app.") }
		// Initialize the display connection before creating a standalone window filter.
		guard NSScreen.main != nil else { fail("A desktop session is required.") }
		guard CGPreflightScreenCaptureAccess() else {
			fail("Screen Recording permission is required for --motion. Run without it to measure CPU and memory.")
		}
		do {
			for _ in 0..<100 {
				if let app = NSRunningApplication.runningApplications(withBundleIdentifier: id)
					.first(where: { $0.executableURL?.resolvingSymlinksInPath() == binary.resolvingSymlinksInPath() }) {
					let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
					if let window = content.windows.first(where: {
						$0.owningApplication?.processID == app.processIdentifier && $0.frame.size == CGSize(width: 1_280, height: 850)
					}) {
						try await observe(window, pid: app.processIdentifier)
						return
					}
				}
				try await Task.sleep(for: .milliseconds(50))
			}
			fail("The test window did not appear.")
		} catch {
			fail(error.localizedDescription)
		}
	}

	static func observe(_ window: SCWindow, pid: pid_t) async throws {
		let options = SCStreamConfiguration()
		options.minimumFrameInterval = CMTime(value: 1, timescale: 120)
		options.width = 1_280
		options.height = 850
		options.showsCursor = false
		options.capturesAudio = false
		if #available(macOS 14.2, *) { options.ignoreShadowsSingleWindow = true }
		options.pixelFormat = kCVPixelFormatType_32BGRA
		options.queueDepth = 7
		let filter = SCContentFilter(desktopIndependentWindow: window)
		let stream = SCStream(filter: filter, configuration: options, delegate: nil)
		let observer = Observer()
		try stream.addStreamOutput(observer, type: .screen, sampleHandlerQueue: observer.queue)
		try await stream.startCapture()
		while kill(pid, 0) == 0 {
			try await Task.sleep(for: .milliseconds(100))
		}
		// WindowServer can stop the stream itself when the test process exits.
		try? await stream.stopCapture()
		let samples = observer.queue.sync { observer.samples }
		FileHandle.standardOutput.write(try JSONEncoder().encode(samples))
	}
}
