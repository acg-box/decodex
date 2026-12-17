// Run the Chrome worker's protocol and ownership checks with system JavaScriptCore.
import CryptoKit
import Foundation
import JavaScriptCore

let directory = URL(fileURLWithPath: CommandLine.arguments[1])
let manifest = try JSONSerialization.jsonObject(with: Data(contentsOf: directory.appendingPathComponent("extension/manifest.json"))) as! [String: Any]
let publicKey = Data(base64Encoded: manifest["key"] as! String)!
let identifier = SHA256.hash(data: publicKey).prefix(16).map { byte in
    String(UnicodeScalar(97 + Int(byte >> 4))!) + String(UnicodeScalar(97 + Int(byte & 15))!)
}.joined()
precondition(identifier == CommandLine.arguments[2], "Native registration must match the actual extension key")

let context = JSContext()!
context.exceptionHandler = { _, error in fputs("\(error?.toString() ?? "JavaScript failure")\n", stderr) }
let parse: @convention(block) (String) -> NSDictionary? = { text in
    guard let parts = URLComponents(string: text), let scheme = parts.scheme, let host = parts.host else { return nil }
    let port = parts.port.map { $0 == 443 && scheme == "https" ? "" : ":\($0)" } ?? ""
    return ["origin": "\(scheme.lowercased())://\(host.lowercased())\(port)", "username": parts.user ?? "", "password": parts.password ?? "", "pathname": parts.percentEncodedPath]
}
context.setObject(parse, forKeyedSubscript: "parseURL" as NSString)
context.evaluateScript(try String(contentsOf: directory.appendingPathComponent("tests/extension_fixture.js"), encoding: .utf8))
context.evaluateScript(try String(contentsOf: directory.appendingPathComponent("extension/background.js"), encoding: .utf8))
context.evaluateScript("runChecks().then(() => { testDone = true; }, e => { testError = String(e.message || e) + '\\n' + String(e.stack || ''); testDone = true; });")
let deadline = Date().addingTimeInterval(5)
while context.objectForKeyedSubscript("testDone")?.toBool() != true && Date() < deadline {
    context.evaluateScript("void 0")
    RunLoop.current.run(until: Date().addingTimeInterval(0.001))
}
guard context.objectForKeyedSubscript("testDone")?.toBool() == true else { fatalError("Extension check timed out") }
let failure = context.objectForKeyedSubscript("testError")?.toString() ?? ""
guard failure.isEmpty else { fputs(failure + "\n", stderr); exit(1) }
print("Extension scope, reconnect, framing and manifest identity passed")

let page = JSContext()!
var pageFailure = ""
page.exceptionHandler = { _, error in pageFailure = error?.toString() ?? "Page adapter failed" }
let adapter = try String(contentsOf: directory.appendingPathComponent("assets/browser-state.js"), encoding: .utf8)
let fixture = try String(contentsOf: directory.appendingPathComponent("tests/browser_state_fixture.js"), encoding: .utf8)
page.evaluateScript(fixture.replacingOccurrences(of: "SCRIPT", with: adapter))
guard pageFailure.isEmpty else { fputs(pageFailure + "\n", stderr); exit(1) }
let pageDeadline = Date().addingTimeInterval(5)
while page.objectForKeyedSubscript("pageDone")?.toBool() != true && Date() < pageDeadline {
    page.evaluateScript("void 0")
    RunLoop.current.run(until: Date().addingTimeInterval(0.001))
}
guard page.objectForKeyedSubscript("pageDone")?.toBool() == true else { fatalError("Page cleanup check timed out") }
let pageError = page.objectForKeyedSubscript("pageError")?.toString() ?? ""
guard pageError.isEmpty else { fputs(pageError + "\n", stderr); exit(1) }
print("Research editor isolation preserves original drafts and unrelated storage")

let images = JSContext()!
var imageFailure = ""
images.exceptionHandler = { _, error in
    imageFailure = error?.toString() ?? "Answer image checks failed"
}
let reader = try String(contentsOf: directory.appendingPathComponent("assets/answer-images.js"), encoding: .utf8)
let imageFixture = try String(contentsOf: directory.appendingPathComponent("tests/answer_images_fixture.js"), encoding: .utf8)
images.evaluateScript(imageFixture.replacingOccurrences(of: "SCRIPT", with: reader))
guard imageFailure.isEmpty else { fputs(imageFailure + "\n", stderr); exit(1) }
print("Research images stay within the completed answer and export limits")
