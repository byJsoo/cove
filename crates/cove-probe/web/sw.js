self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) =>
  event.waitUntil(self.clients.claim()),
);
self.addEventListener("fetch", (event) => {
  if (new URL(event.request.url).pathname.endsWith("/sw-ping")) {
    event.respondWith(
      new Response("direct service worker ok", {
        status: 200,
        headers: { "content-type": "text/plain" },
      }),
    );
  }
});
