# Browser demo

The static preview at `/demo/` is a playable example of the Channel Rack workflow. It uses Web Audio, not the native engine. It needs no server-side process and does not upload project data.

From the repo root, assemble a standalone deployment and test it:

```sh
bash scripts/package-browser-demo.sh /tmp/synkopa-demo
python3 -m http.server 8080 --bind 127.0.0.1 --directory /tmp/synkopa-demo
```

Open <http://127.0.0.1:8080/demo/>. For production, copy the assembled files to a dedicated static web root and serve it over HTTPS. Point the demo host's root at `/demo/` with a redirect. Keep the existing desktop download site separate. No runtime secrets are needed.

The native-engine browser build is tracked separately in [#458](https://github.com/miskibin/synkopa/issues/458).
