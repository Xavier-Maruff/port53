<script lang="ts">
    import { onMount } from "svelte";
    import { browser } from "$lib/browser.svelte";
    import ErrorPage from "$lib/components/ErrorPage.svelte";
    import BrowserFrame from "$lib/components/BrowserFrame.svelte";

    onMount(() => {
        if (!browser.content && browser.status === "idle") {
            browser.navigate("port53://welcome");
        }
    });

    function getDomain(url: string) {
        return url.replace("port53://", "");
    }
</script>

{#if browser.status.startsWith("error_")}
    <div class="theme-gradient"></div>
    <main class="flex flex-col min-h-full w-full">
        <div class="max-w-4xl mx-auto pt-8 px-8 w-full">
            {#if browser.status === "error_resolve"}
                <ErrorPage
                    title="Domain Not Found"
                    message="We couldn't find an address for"
                    domain={getDomain(browser.url)}
                    code="ERR_NAME_NOT_RESOLVED"
                    variant="error"
                />
            {:else if browser.status === "error_route_not_found"}
                <ErrorPage
                    title="Route Not Found"
                    message="The domain exists, but there is no Port53 route at"
                    domain={getDomain(browser.url)}
                    code="ERR_ROUTE_NOT_FOUND"
                    variant="warning"
                />
            {:else if browser.status === "error_no_records"}
                <ErrorPage
                    title="No Content Found"
                    message="The domain exists, but it doesn't have any valid Port53 content."
                    code="ERR_NO_TXT_RECORDS"
                    variant="warning"
                />
            {:else if browser.status === "error_malformed_record"}
                <ErrorPage
                    title="Malformed Record"
                    message="The domain exists, but the TXT record listing could not be parsed by the Port53 protocol."
                    code="ERR_MALFORMED_RECORD"
                    variant="error"
                />
            {:else}
                <ErrorPage
                    title="System Error"
                    message={browser.errorDetail ||
                        "An unexpected error occurred."}
                    code="ERR_SYSTEM_FAILURE"
                    variant="error"
                />
            {/if}
        </div>
    </main>
{:else if browser.content}
    <BrowserFrame content={browser.content} />
{:else}
    <div class="theme-gradient"></div>
{/if}
