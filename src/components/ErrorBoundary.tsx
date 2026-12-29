import { Component, type ErrorInfo, type ReactNode } from "react";

interface ErrorBoundaryProps {
  children: ReactNode;
}

interface ErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
}

export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = {
    hasError: false,
    errorMessage: "",
  };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return {
      hasError: true,
      errorMessage: error?.message || "Unexpected rendering error",
    };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("[QuickShelf ErrorBoundary]", error, info.componentStack);
  }

  handleReload = () => {
    this.setState({ hasError: false, errorMessage: "" });
    window.location.reload();
  };

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }

    return (
      <div className="flex h-screen w-screen items-center justify-center bg-obsidian p-6 text-bone">
        <div className="w-full max-w-md rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface p-6 shadow-2xl space-y-4">
          <div>
            <span className="block font-mono text-[10px] uppercase tracking-wider text-crimson">
              Workspace Recovery
            </span>
            <h1 className="mt-1 font-display text-2xl text-bone">QuickShelf hit an unexpected error</h1>
          </div>
          <p className="text-xs leading-relaxed text-stone">
            Your media files, SQLite library, and learned editorial memory are untouched. Reload the
            workspace to recover cleanly.
          </p>
          {this.state.errorMessage && (
            <pre className="max-h-28 overflow-auto rounded-[3px] border border-[rgba(239,238,232,0.10)] bg-obsidian p-2.5 font-mono text-[11px] text-ash whitespace-pre-wrap">
              {this.state.errorMessage}
            </pre>
          )}
          <div className="flex justify-end">
            <button
              type="button"
              onClick={this.handleReload}
              className="rounded-[3px] bg-bone px-4 py-1.5 text-xs font-medium text-obsidian hover:bg-white transition-colors"
            >
              Reload QuickShelf
            </button>
          </div>
        </div>
      </div>
    );
  }
}
