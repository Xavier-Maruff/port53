<script lang="ts">
    import { browser } from "$lib/browser.svelte";
    import { onMount } from "svelte";

    interface Props {
        content: string;
    }

    type Command = "navigate" | "setUrl";
    type BrowserEvent = "navigated";

    interface Message<T = Command | BrowserEvent> {
        msgType: T;
        data: any;
    }

    let { content }: Props = $props();
    let frameUrl = $derived(stripHash(browser.loadedUrl));

    let url: URL;

    function stripHash(href: string) {
        const idx = href.indexOf("#");
        return idx === -1 ? href : href.slice(0, idx);
    }

    function injectScript(doc: string, baseUrl: string): string {
        const injectedDeps = [
            `let url;`,
            updateUrl,
            attachListeners,
            scrollToHash,
            onNavigate,
            `onNavigate("${baseUrl}");`,
            `attachListeners(url);`,
        ];
        const headOpen = doc.indexOf(">", doc.indexOf("<head")) + 1;

        return (
            doc.substring(0, headOpen) +
            "<script" +
            `>${injectedDeps.map((a) => a.toString()).join("\n")}` +
            "</" +
            "script>" +
            doc.substring(headOpen)
        );
    }

    function onNavigate(href: string) {
        url = URL.parse(href) as URL;
        if (url.hash) {
            scrollToHash(url.hash);
        }
        //todo: handle query params
    }

    function attachListeners(url: URL) {
        window.addEventListener("message", (event) => {
            const msg: Message<BrowserEvent> = event.data;
            eval('console.log("Iframe received message:", msg);');

            switch (msg.msgType) {
                case "navigated":
                    onNavigate(msg.data);
                    break;

                default:
                    console.warn(`Unknown message type "${msg.msgType}"`);
                    break;
            }
        });

        document.addEventListener("click", (event) => {
            let target = event?.target as Element;
            const closest = target.closest("a");

            if (closest) {
                event.preventDefault();
                event.stopPropagation();
                const href = closest.getAttribute("href");
                if (!href) {
                    return;
                }

                if (href.startsWith("/")) {
                    //relative to base
                    window.parent.postMessage({
                        msgType: "navigate",
                        data: "port53://" + url?.host + href,
                    });
                } else if (href.startsWith("#")) {
                    window.parent.postMessage({
                        msgType: "setUrl",
                        data: url?.href.split("#")[0] + href,
                    });
                    scrollToHash(href);
                } else {
                    window.parent.postMessage({
                        msgType: "navigate",
                        data: href,
                    });
                }
            }
        });
    }

    function updateUrl(href: string) {
        url = URL.parse(href) as URL;
    }

    function scrollToHash(hash: string) {
        console.log("Scrolling to hash " + hash);
        const elem = document.querySelector(hash);
        if (!elem) {
            return;
        }
        elem.scrollIntoView();
    }

    onMount(() => {
        window.addEventListener("message", async (event) => {
            const msg: Message<Command> = event.data;
            console.log("Received message:", msg);
            switch (msg.msgType) {
                case "navigate":
                    await browser.navigate(msg.data);
                    break;

                case "setUrl":
                    browser.setUrl(msg.data);
                    break;

                default:
                    console.warn(`Unknown message type "${msg.msgType}"`);
                    break;
            }
        });
    });

    //need to two-way bind url, allow query params, hash scrolling, and intercept links
</script>

<div class="w-full flex-1 flex flex-col relative h-full">
    <iframe
        bind:this={browser.frame}
        title="Browser Frame"
        srcdoc={injectScript(content, frameUrl)}
        class="w-full h-full flex-1 border-none bg-white"
    ></iframe>
</div>
