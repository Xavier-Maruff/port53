<script lang="ts">
    import ThemeSwitcher from "./ThemeSwitcher.svelte";
    import WindowControls from "./WindowControls.svelte";
    import Button from "./Button.svelte";
    import { ChevronLeft, ChevronRight, RefreshCcw } from "lucide-svelte";
    import { browser } from "$lib/browser.svelte";

    function goBack() {
        browser.goBack();
    }

    function goForward() {
        browser.goForward();
    }

    function refresh() {
        browser.refresh();
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Enter") {
            browser.navigate(browser.url, true);
            (e.target as HTMLInputElement).blur();
        }
    }

    let progress = $state(0);

    $effect(() => {
        if (browser.status === "loading") {
            progress = 10;
            const t1 = setTimeout(() => (progress = 40), 500);
            const t2 = setTimeout(() => (progress = 70), 1500);
            const t3 = setTimeout(() => (progress = 90), 3000);
            return () => {
                clearTimeout(t1);
                clearTimeout(t2);
                clearTimeout(t3);
            };
        } else {
            progress = 100;
            const t = setTimeout(() => (progress = 0), 200);
            return () => clearTimeout(t);
        }
    });
</script>

<nav
    data-tauri-drag-region
    class="w-full h-10 bg-white/40 dark:bg-gray-400/20 backdrop-blur-xl border-b border-white/40 dark:border-white/10 z-50 flex items-center px-2 justify-between gap-4"
>
    <div class="flex items-center gap-3 pointer-events-none">
        <div class="pointer-events-auto">
            <WindowControls />
        </div>
        <div class="h-4 w-px bg-black/10 dark:bg-white/10 mx-1"></div>
        <div class="flex items-center gap-1 pointer-events-auto">
            <Button onclick={goBack} ariaLabel="Back" variant="ghost">
                <ChevronLeft class="h-4 w-4" />
            </Button>
            <Button onclick={goForward} ariaLabel="Forward" variant="ghost">
                <ChevronRight class="h-4 w-4" />
            </Button>
            <Button onclick={refresh} ariaLabel="Refresh" variant="ghost">
                <RefreshCcw class="h-4 w-4" />
            </Button>
        </div>
    </div>

    <div
        class="flex-1 mx-auto absolute top-1 left-0 right-0 w-full max-w-2xl pointer-events-none"
    >
        <div class="relative w-full pointer-events-auto">
            <input
                type="text"
                bind:value={browser.url}
                onkeydown={handleKeydown}
                class="w-full bg-slate-200/60 dark:bg-black/30 border border-slate-200 dark:border-white/5 rounded-lg py-1.5 px-3 text-xs font-mono text-slate-700 dark:text-slate-200 text-center focus:outline-none focus:ring-1 focus:ring-brand-purple/30 focus:bg-white dark:focus:bg-black/50 transition-all"
                spellcheck="false"
            />
            {#if progress > 0}
                <div
                    class="absolute bottom-0 left-0 h-0.5 bg-brand-purple rounded-b-lg transition-all duration-300 ease-out z-10"
                    style="width: {progress}%"
                ></div>
            {/if}
        </div>
    </div>

    <div class="flex items-center pointer-events-none">
        <div class="pointer-events-auto">
            <ThemeSwitcher />
        </div>
    </div>
</nav>
