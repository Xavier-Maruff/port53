<script lang="ts">
    import "./layout.css";
    import NavBar from "$lib/components/NavBar.svelte";

    const { children } = $props();
</script>

<div
    class="flex flex-col h-screen w-screen bg-white dark:bg-slate-950 rounded-xl overflow-hidden border border-black/5 dark:border-white/5 relative z-0"
>
    <NavBar />
    <div class="flex-1 relative w-full">
        <div class="absolute inset-0 overflow-y-auto overflow-x-hidden">
            {@render children()}
        </div>
    </div>
</div>
