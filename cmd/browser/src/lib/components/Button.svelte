<script lang="ts">
    import type { Snippet } from "svelte";

    type ButtonVariant = "primary" | "secondary" | "ghost" | "outline";

    interface Props {
        onclick?: (event: MouseEvent) => void;
        ariaLabel?: string;
        class?: string;
        variant?: ButtonVariant;
        children: Snippet;
    }

    let {
        onclick,
        ariaLabel,
        class: className = "",
        variant = "ghost",
        children,
    }: Props = $props();

    const variants: Record<ButtonVariant, string> = {
        primary:
            "bg-brand-purple text-white hover:bg-brand-purple/90 shadow-sm transition-all duration-200",
        secondary:
            "bg-brand-orange text-white hover:bg-brand-orange/90 shadow-sm transition-all duration-200",
        ghost: "text-slate-600 dark:text-slate-300",
        outline:
            "border border-slate-200 dark:border-white/10 hover:bg-slate-50 dark:hover:bg-white/5 text-slate-600 dark:text-slate-300 transition-all duration-200",
    };
</script>

<button
    {onclick}
    aria-label={ariaLabel}
    class="p-2 rounded-lg cursor-pointer flex items-center justify-center {variants[
        variant
    ]} {className}"
>
    {@render children()}
</button>
