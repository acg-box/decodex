// Read only pixels already available to this exact answer. Never follow a link or reload an image.
((expectedUrl, expectedId, maxImages, maxChars, maxPixels) => {
  const url = location.href;
  if (!expectedId || url !== expectedUrl ||
      !/^https:\/\/chatgpt\.com\/(?:g\/g-p-[^/?#]+\/)?c\/[A-Za-z0-9-]+$/.test(url)) return null;

  const boundary = "[data-message-author-role],[data-chatgpt-search-message-ids]";
  const messages = Array.from(document.querySelectorAll(boundary))
    .filter(node => !node.parentElement?.closest(boundary));
  const last = messages.pop();
  const role = last?.getAttribute("data-message-author-role");
  const searchRole = last?.getAttribute("data-chatgpt-search-unit-key")?.split(":").pop();
  if ((role ?? searchRole) !== "assistant" || (searchRole && searchRole !== "assistant")) return null;

  // A search unit can group several message IDs. Never attribute the whole unit to its first ID.
  function ids(node) {
    const values = new Set((node.getAttribute("data-chatgpt-search-message-ids") || "").split(/\s+/));
    values.delete("");
    for (const key of ["data-message-id", "data-chatgpt-selection-message-id"]) {
      const id = node.getAttribute(key);
      if (id) values.add(id);
    }
    for (const part of node.querySelectorAll("[data-chatgpt-selection-message-id]")) {
      if (part.closest(boundary) === node) values.add(part.getAttribute("data-chatgpt-selection-message-id"));
    }
    return values;
  }
  const current = ids(last);
  if (current.size !== 1 || !current.has(expectedId) || messages.some(node => ids(node).has(expectedId))) return null;

  const body = '.markdown,[data-markdown-text-style="assistant-message"]';
  const excluded = 'button,[role="button"],[hidden],[inert],[aria-hidden="true"],' +
    '[class*="avatar" i],[data-testid*="avatar" i],[alt="avatar" i],' +
    '[class*="icon" i],[data-testid*="icon" i],[alt="icon" i]';
  const images = [];
  let omitted = 0, attempts = 0, remaining = maxChars;
  for (const media of last.querySelectorAll("img,canvas")) {
    if (media.closest(boundary) !== last || !last.contains(media.closest(body)) ||
        media.closest(excluded) || !media.checkVisibility({checkOpacity: true, checkVisibilityCSS: true})) continue;
    const rect = media.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0 || Math.max(rect.width, rect.height) < 48) continue;

    const image = media.localName === "img";
    const width = image ? media.naturalWidth : media.width;
    const height = image ? media.naturalHeight : media.height;
    if ((image && !media.complete) || !width || !height || width * height > maxPixels ||
        width > 16384 || height > 16384 ||
        images.length >= maxImages || remaining <= 0 || attempts >= 2 * maxImages) {
      omitted++;
      continue;
    }
    // Bound expensive attempts even when every canvas is tainted or too large to return.
    attempts++;
    try {
      const copy = document.createElement("canvas");
      copy.width = width;
      copy.height = height;
      const context = copy.getContext("2d");
      context.drawImage(media, 0, 0, width, height);
      const pixels = context.getImageData(0, 0, width, height).data;
      let alpha = 3;
      while (alpha < pixels.length && pixels[alpha] === 0) alpha += 4;
      if (alpha >= pixels.length) {
        omitted++;
        continue;
      }
      const prefix = "data:image/png;base64,";
      const encoded = copy.toDataURL("image/png");
      const length = encoded.length - prefix.length;
      if (!encoded.startsWith(prefix) || length <= 0 || length > remaining) {
        omitted++;
        continue;
      }
      images.push(encoded.slice(prefix.length));
      remaining -= length;
    } catch {
      // Cross-origin pixels and failed decodes must not prevent reading the text or later images.
      omitted++;
    }
  }
  return {url, messageId: expectedId, images, omitted};
})
