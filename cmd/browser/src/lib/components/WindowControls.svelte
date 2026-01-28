<script lang="ts">
    import { getCurrentWindow } from "@tauri-apps/api/window";

    const appWindow = getCurrentWindow();

    function close() {
        appWindow.close();
    }

    function minimize() {
        appWindow.minimize();
    }

    function maximize() {
        appWindow.toggleMaximize();
    }
</script>

<div class="flex items-center gap-2 px-2" data-tauri-drag-region>
    <button
        onclick={close}
        class="w-3 h-3 rounded-full bg-[#FF5F57] hover:bg-[#FF5F57]/80 border border-[#E0443E] flex items-center justify-center group shadow-sm"
        aria-label="Close"
    >
        <svg
            class="w-2 h-2 text-black/60 opacity-0 group-hover:opacity-100"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
        >
            <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="4"
                d="M6 18L18 6M6 6l12 12"
            />
        </svg>
    </button>
    <button
        onclick={minimize}
        class="w-3 h-3 rounded-full bg-[#FEBC2E] hover:bg-[#FEBC2E]/80 border border-[#D3A124] flex items-center justify-center group shadow-sm"
        aria-label="Minimize"
    >
        <svg
            class="w-2 h-2 text-black/60 opacity-0 group-hover:opacity-100"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
        >
            <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="4"
                d="M5 12h14"
            />
        </svg>
    </button>
    <button
        onclick={maximize}
        class="w-3 h-3 rounded-full bg-[#28C840] hover:bg-[#28C840]/80 border border-[#23A934] flex items-center justify-center group shadow-sm"
        aria-label="Maximize"
    >
        <svg
            class="w-2 h-2 text-black/60 opacity-0 group-hover:opacity-100"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
        >
            <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="4"
                d="M8 3v3a2 2 0 01-2 2H3m18 0h-3a2 2 0 01-2-2V3m0 18v-3a2 2 0 012-2h3M3 16h3a2 2 0 012 2v3"
            />
        </svg>
    </button>
</div>
