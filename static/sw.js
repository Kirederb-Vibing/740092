// Online only. Never cache private responses on a shared device.
self.addEventListener("fetch", (event) => {
  if (event.request.mode === "navigate")
    event.respondWith(fetch(event.request));
});
