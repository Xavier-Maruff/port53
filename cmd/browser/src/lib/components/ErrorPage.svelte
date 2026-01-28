<script lang="ts">
    import type { Snippet } from "svelte";

    type ErrorVariant = "error" | "warning";

    interface Props {
        title: string;
        message: string;
        code: string;
        variant?: ErrorVariant;
        domain?: string;
    }

    let { title, message, code, variant = "error", domain }: Props = $props();

    const variants = {
        error: {
            bg: "bg-red-100 dark:bg-red-900/20",
            icon: "text-red-500",
            mono: "text-slate-500 dark:text-slate-500",
        },
        warning: {
            bg: "bg-amber-100 dark:bg-amber-900/20",
            icon: "text-amber-500",
            mono: "text-slate-500 dark:text-slate-500",
        },
    };

    let currentVariant = $derived(variants[variant]);
</script>

<div
    class="flex flex-col items-start justify-center min-h-[60vh] w-full max-w-3xl mx-auto px-4"
>
    <h1 class="font-display text-5xl font-bold text-slate-900 dark:text-white">
        {title}
    </h1>
    <p
        class="text-slate-600 dark:text-slate-400 max-w-xl text-md text-pretty mt-6"
    >
        {message}
        {#if domain}
            <span
                class="font-mono text-slate-800 dark:text-slate-200 bg-slate-100 dark:bg-white/10 px-1.5 py-0.5 rounded"
                >{domain}</span
            >
        {/if}
    </p>
    <div class="text-sm mt-2 font-mono {currentVariant.mono}">
        {code}
    </div>
</div>
