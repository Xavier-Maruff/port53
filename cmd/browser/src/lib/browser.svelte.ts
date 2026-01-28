import { goto } from "$app/navigation";
import { invoke } from "@tauri-apps/api/core";

export type BrowserStatus =
  | "idle"
  | "loading"
  | "success"
  | "error_resolve"
  | "error_route_not_found"
  | "error_no_records"
  | "error_malformed_record"
  | "error_system";

interface PageData {
  url: string;
  content: string;
}

interface BrowserError {
  type:
    | "DomainNotFound"
    | "RecordNotFound"
    | "InvalidRecord"
    | "NetworkError"
    | "SystemError";
  message: string;
}

class BrowserState {
  url = $state("port53://welcome");
  loadedUrl = $state("port53://welcome");
  content = $state("");
  status = $state<BrowserStatus>("idle");
  errorDetail = $state("");
  frame: HTMLIFrameElement | null = $state(null);

  private async handleCommand(command: string, args: any = {}) {
    this.status = "loading";
    this.errorDetail = "";

    try {
      const res = await invoke<PageData>(command, args);

      this.url = res.url;
      this.loadedUrl = res.url;
      this.content = res.content;
      this.status = "success";

      return res;
    } catch (e: any) {
      console.error("Browser Error:", e);
      if (typeof e === "string") {
        try {
          const parsed = JSON.parse(e);
          this.mapError(parsed);
        } catch {
          this.status = "error_system";
          this.errorDetail = e;
        }
      } else if (typeof e === "object" && e !== null && "type" in e) {
        this.mapError(e as BrowserError);
      } else {
        this.status = "error_system";
        this.errorDetail = JSON.stringify(e);
      }
    }
  }

  private mapError(err: BrowserError) {
    this.errorDetail = err.message;
    switch (err.type) {
      case "DomainNotFound":
        this.status = "error_resolve";
        break;
      case "RecordNotFound":
        if (err.message.toLowerCase().includes("route not found")) {
          this.status = "error_route_not_found";
        } else {
          this.status = "error_no_records";
        }
        break;
      case "InvalidRecord":
        this.status = "error_malformed_record";
        break;
      default:
        this.status = "error_system";
        break;
    }
  }

  private stripQueryHash(url: string) {
    const idx = url.search(/[?#]/);
    return idx === -1 ? url : url.slice(0, idx);
  }

  async navigate(url: string, force: boolean = false) {
    url = url.trim();

    if (!url.startsWith("port53://") && url !== "welcome") {
      url = "port53://" + url;
    }

    const nextBase = this.stripQueryHash(url);
    const loadedBase = this.stripQueryHash(this.loadedUrl);

    this.url = url;

    if (url === "port53://welcome") {
      this.status = "success";
      this.loadedUrl = url;
      goto("/welcome");
      return;
    }

    if (nextBase === loadedBase && this.status === "success" && !force) {
      console.log("Skipping navigation...");
      this.loadedUrl = url;
      return;
    }

    goto("/");

    console.log("Navigating...");
    await this.handleCommand("navigate", { url });

    if (this.frame) {
      this.frame.contentWindow.postMessage({
        msgType: "navigated",
        data: url,
      });
    } else {
      console.warn("No navigation event emitted, invalid frame");
    }
  }

  setUrl(url: string, updateLoaded = false) {
    if (this.url === url && (!updateLoaded || this.loadedUrl === url)) {
      return;
    }
    this.url = url;

    if (updateLoaded) {
      this.loadedUrl = url;
    }
  }

  async goBack() {
    try {
      const res = await invoke<PageData | null>("go_back");
      if (res) {
        this.url = res.url;
        this.loadedUrl = res.url;
        this.content = res.content;
        this.status = "success";
      }
    } catch (e) {
      console.error(e);
    }
  }

  async goForward() {
    try {
      const res = await invoke<PageData | null>("go_forward");
      if (res) {
        this.url = res.url;
        this.loadedUrl = res.url;
        this.content = res.content;
        this.status = "success";
      }
    } catch (e) {
      console.error(e);
    }
  }

  async refresh() {
    await this.navigate(this.url, true);
  }
}

export const browser = new BrowserState();
