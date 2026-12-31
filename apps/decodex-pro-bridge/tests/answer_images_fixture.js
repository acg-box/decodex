// Run the production adapter with an isolated DOM and opaque stand-ins for PNG bytes.
const read = SCRIPT;
const url = "https://chatgpt.com/c/answer-test";
const location = {href: url};
function check(ok, reason) { if (!ok) throw Error(reason); }
let requests = 0, draws = 0;
function fetch() { requests++; throw Error("Unexpected request"); }
function Image() { requests++; throw Error("Unexpected image load"); }

function element(parentElement, selectors, attributes = {}) {
  const node = {
    parentElement, selectors, attributes, children: [],
    getAttribute(key) { return this.attributes[key] ?? null; },
    matches(selector) { return selector.split(",").some(part => this.selectors.includes(part)); },
    closest(selector) { return this.matches(selector) ? this : this.parentElement?.closest(selector) ?? null; },
    contains(child) {
      for (let item = child; item; item = item.parentElement) if (item === this) return true;
      return false;
    },
    querySelectorAll(selector) {
      const found = [];
      for (const child of this.children) {
        if (child.matches(selector)) found.push(child);
        found.push(...child.querySelectorAll(selector));
      }
      return found;
    }
  };
  parentElement?.children.push(node);
  return node;
}
const document = element(null, []);
document.createElement = tag => {
  if (tag !== "canvas") { requests++; throw Error("Only a local canvas is allowed"); }
  let source;
  return {
    getContext() {
      return {
        drawImage(media, x, y, w, h) {
          draws++;
          source = media;
          check(!x && !y && w === 240 && h === 120, "The adapter changed the image geometry");
          if (media.broken) throw Error("Decode failed");
        },
        getImageData() {
          if (source.tainted) throw Error("Cross-origin pixels");
          return {data: [0, 0, 0, 0, 0, 0, 0, source.empty ? 0 : 255]};
        }
      };
    },
    toDataURL(mime) {
      check(mime === "image/png" && this.width === 240 && this.height === 120, "Wrong canvas format or size");
      return source.data ? "data:image/png;base64," + source.data : "data:,";
    }
  };
};
function message(role, id, parent = document) {
  return element(parent, ["[data-message-author-role]"], {"data-message-author-role": role, "data-message-id": id});
}
function media(parent, data, options = {}) {
  const localName = options.localName ?? "img";
  return Object.assign(element(parent, [localName]), {
    localName, data, complete: true, naturalWidth: 240, naturalHeight: 120, width: 240, height: 120,
    checkVisibility(options) { return !this.hidden && options.checkOpacity && options.checkVisibilityCSS; },
    getBoundingClientRect() { return {width: 120, height: 60}; }
  }, options);
}
function result(images, omitted, max = 4, chars = 1024) {
  const actual = read(location.href, "a", max, chars, 240 * 120);
  check(actual?.url === location.href && actual.messageId === "a", "Unexpected binding");
  check(JSON.stringify(actual.images) === JSON.stringify(images) && actual.omitted === omitted, JSON.stringify(actual));
}
media(element(message("assistant", "earlier"), [".markdown"]), "earlier");
media(message("user", "u"), "prompt");
const answer = message("assistant", "a");
media(answer, "outside");
const body = element(answer, [".markdown"]);
media(element(body, ["button"]), "button");
media(element(body, ['[class*="avatar" i]']), "avatar");
media(element(body, ['[data-testid*="icon" i]']), "icon");
media(element(body, ["[hidden]"]), "hidden");
media(body, "hidden by CSS", {hidden: true});
media(element(message("assistant", "nested", body), [".markdown"]), "nested");
media(body, "small", {getBoundingClientRect: () => ({width: 16, height: 16})});
media(body, "huge", {naturalWidth: 241});
media(body, "panorama", {naturalWidth: 16385, naturalHeight: 1});
media(body, "unloaded", {complete: false});
media(body, "missing", {naturalHeight: 0});
media(body, "AAAA");
media(body, "tainted", {tainted: true});
media(body, "BBBB", {localName: "canvas"});
media(body, "blank", {localName: "canvas", empty: true});
media(body, "bad", {broken: true});
media(body, "");
result(["AAAA", "BBBB"], 8);
check(draws === 6, "Unrelated or oversized images were drawn");
result(["AAAA"], 9, 1);
result(["AAAA"], 9, 4, 7);
answer.attributes["data-chatgpt-search-unit-key"] = "unit:user";
check(read(url, "a") === null, "Accepted conflicting author roles");
delete answer.attributes["data-chatgpt-search-unit-key"];
check(read(url, "earlier") === null, "Accepted a previous message");
check(read(url + "-other", "a") === null, "Accepted a different conversation");
message("user", "next");
check(read(url, "a") === null, "Accepted an advanced conversation");
message("assistant", "a");
check(read(url, "a") === null, "Accepted a duplicate answer");

document.children = [];
location.href = "https://chatgpt.com/g/g-p-owned/c/answer-test";
const unit = element(document, ["[data-chatgpt-search-message-ids]"], {
  "data-chatgpt-search-message-ids": "a", "data-chatgpt-search-unit-key": "unit:assistant"
});
const text = element(unit, ['[data-markdown-text-style="assistant-message"]', "[data-chatgpt-selection-message-id]"],
  {"data-chatgpt-selection-message-id": "a"});
for (let i = 0; i < 5; i++) media(text, "CCCC", {tainted: i < 2});
draws = 0;
result([], 5, 1);
check(draws === 2, "Failed exports did not respect the attempt limit");
result(["CCCC", "CCCC", "CCCC"], 2);
text.attributes["data-chatgpt-selection-message-id"] = "other";
check(read(location.href, "a") === null, "Accepted mismatched selection identity");
text.attributes["data-chatgpt-selection-message-id"] = "a";
unit.attributes["data-chatgpt-search-message-ids"] = "a b";
check(read(location.href, "a") === null, "Accepted an ambiguous search unit");
unit.attributes["data-chatgpt-search-message-ids"] = "a";
for (const wrong of [url + "?q=1", "https://chatgpt.com/", "https://chatgpt.com.invalid/c/answer-test"]) {
  location.href = wrong;
  check(read(wrong, "a") === null, "Accepted an invalid ChatGPT URL");
}
check(requests === 0, "The adapter tried to load new content");
