// Starts the WebAssembly program. This file exists so that the page needs no
// inline script.
import init from "/app.js";
init({ module_or_path: "/app_bg.wasm" }).catch((error) => {
  console.error(error);
  document.body.textContent =
    "TSStoat: WebAssembly ne démarre pas. / WebAssembly does not start.";
});
