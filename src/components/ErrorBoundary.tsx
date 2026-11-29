import { Component, type ErrorInfo, type ReactNode } from "react";
import { backend } from "../lib/backend";
import { translate } from "../i18n";
import { getSettings } from "../lib/settings";

interface State { error: Error | null; info: string }

/** Last line of defence: a render error shows this screen instead of a blank window. */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null, info: "" };

  static getDerivedStateFromError(error: Error): Partial<State> { return { error }; }

  componentDidCatch(error: Error, info: ErrorInfo) {
    this.setState({ info: info.componentStack ?? "" });
    void backend.logFrontend("error", `render error: ${error.message}`);
  }

  render() {
    if (!this.state.error) return this.props.children;
    const lang = getSettings().lang;
    const t = (k: "crash.title" | "crash.sub" | "crash.copy" | "crash.reload") => translate(lang, k);
    const details = `${this.state.error.message}\n${this.state.error.stack ?? ""}\n${this.state.info}`.trim();
    return (
      <div className="crash">
        <img src="/logo.png" alt="" />
        <h1>{t("crash.title")}</h1>
        <p className="muted">{t("crash.sub")}</p>
        <pre className="mono">{details.slice(0, 1200)}</pre>
        <div className="row gap" style={{ justifyContent: "center" }}>
          <button className="btn" onClick={() => void navigator.clipboard?.writeText(details)}>{t("crash.copy")}</button>
          <button className="btn-primary" onClick={() => location.reload()}>{t("crash.reload")}</button>
        </div>
      </div>
    );
  }
}
