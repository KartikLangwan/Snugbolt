import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { backend } from "./lib/backend";
import { installLinkHandler } from "./lib/external";
import { initSettings } from "./lib/settings";
import "./styles.css";

installLinkHandler();
// Errors outside React (timers, promises) go to the app log so a bug report has something to show.
window.addEventListener("error", (e) => void backend.logFrontend("error", `${e.message} (${e.filename}:${e.lineno})`));
window.addEventListener("unhandledrejection", (e) => void backend.logFrontend("error", `unhandled promise rejection: ${String(e.reason)}`));

void initSettings().finally(() => ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
));
