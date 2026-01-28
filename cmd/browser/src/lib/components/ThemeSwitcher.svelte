<script lang="ts">
    import { onMount } from "svelte";
    import Button from "./Button.svelte";
    import { Moon, Sun } from "lucide-svelte";

    let isDark = $state(false);

    function toggleTheme() {
        isDark = !isDark;
        updateTheme();
    }

    function updateTheme() {
        if (isDark) {
            document.documentElement.classList.add("dark");
            localStorage.setItem("theme", "dark");
        } else {
            document.documentElement.classList.remove("dark");
            localStorage.setItem("theme", "light");
        }
    }

    onMount(() => {
        const storedTheme = localStorage.getItem("theme");
        if (
            storedTheme === "dark" ||
            (!storedTheme &&
                window.matchMedia("(prefers-color-scheme: dark)").matches)
        ) {
            isDark = true;
        } else {
            isDark = false;
        }
        updateTheme();
    });
</script>

<Button onclick={toggleTheme} ariaLabel="Toggle Theme">
    {#if isDark}
        <Moon class="h-4 w-4" />
    {:else}
        <Sun class="h-4 w-4" />
    {/if}
</Button>
