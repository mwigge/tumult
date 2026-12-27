<script lang="ts">
    import { onMount } from 'svelte';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { api } from '#lib/api.js';
    import { TAGLINE } from '#lib/brand.js';
    import State from '#lib/components/State.svelte';
    import Title from '#lib/components/Title.svelte';
    import { returnPath } from '#lib/return-path.js';

    // The page the sign-in link came from, to go back to; else the overview.
    const next = $derived(returnPath(page.url.searchParams.get('next')));

    let username = $state('');
    let password = $state('');
    let error: string | null = $state(null);
    let submitting = $state(false);

    // After a successful login with must_change, swap to the password form.
    // The one-time password just used stays in `password` (readonly field).
    let mustChange = $state(false);
    let newPassword = $state('');
    let confirmPassword = $state('');
    // A password change ends every session of the user, this one too: the
    // sign-in form comes back with a note, for a sign in with the new one.
    let changed = $state(false);

    // A new demo has a known password, and the server says so. When it does
    // not answer, the page says nothing: the sign-in itself shows the error.
    let demo = $state(false);
    onMount(() => {
        api.me()
            .then((me) => (demo = me.demo_sign_in === true))
            .catch(() => (demo = false));
    });

    async function submitLogin() {
        if (submitting) return;
        submitting = true;
        error = null;
        try {
            const res = await api.login(username, password);
            if (res.must_change) {
                mustChange = true;
            } else {
                await goto(next);
            }
        } catch (e) {
            error = e instanceof Error ? e.message : String(e);
        } finally {
            submitting = false;
        }
    }

    async function submitChange() {
        if (submitting) return;
        if (newPassword !== confirmPassword) {
            error = 'The two new passwords are not the same. Type the new password twice.';
            return;
        }
        submitting = true;
        error = null;
        try {
            await api.changePassword(password, newPassword);
            password = '';
            newPassword = '';
            confirmPassword = '';
            mustChange = false;
            changed = true;
        } catch (e) {
            error = e instanceof Error ? e.message : String(e);
        } finally {
            submitting = false;
        }
    }
</script>

<Title name="Sign in" />

<div class="login-wrap">
    <div class="panel login-panel">
        <div class="brand">
            <h1 class="name">Tumult</h1>
            <div class="tag">{TAGLINE}</div>
        </div>

        {#if !mustChange}
            {#if demo}
                <p class="hint">This is the demo. Sign in as admin with the password admin.</p>
            {/if}
            <form
                onsubmit={(e) => {
                    e.preventDefault();
                    submitLogin();
                }}
            >
                {#if changed}
                    <State
                        kind="empty"
                        role="status"
                        style="padding: var(--space-1) 0; text-align: left"
                    >
                        Your password is changed. Sign in with your new password.
                    </State>
                {/if}
                <label>
                    Username
                    <input type="text" bind:value={username} autocomplete="username" required />
                </label>
                <label>
                    Password
                    <input
                        type="password"
                        bind:value={password}
                        autocomplete="current-password"
                        required
                    />
                </label>
                {#if error}
                    <State kind="error" style="padding: var(--space-1) 0; text-align: left">
                        {error}
                    </State>
                {/if}
                <button
                    class="primary"
                    type="submit"
                    disabled={submitting || !username || !password}
                >
                    {submitting ? 'Signing in…' : 'Sign in'}
                </button>
            </form>
        {:else}
            <p class="hint">This password was for one time only. Set a new password to continue.</p>
            <form
                onsubmit={(e) => {
                    e.preventDefault();
                    submitChange();
                }}
            >
                <label>
                    Current (one-time) password
                    <input type="password" value={password} readonly />
                </label>
                <label>
                    New password
                    <input
                        type="password"
                        bind:value={newPassword}
                        autocomplete="new-password"
                        minlength="12"
                        required
                    />
                </label>
                <label>
                    Confirm new password
                    <input
                        type="password"
                        bind:value={confirmPassword}
                        autocomplete="new-password"
                        minlength="12"
                        required
                    />
                </label>
                <div class="hint">
                    At least 12 characters. Keep it: Tumult does not show it again.
                </div>
                {#if error}
                    <State kind="error" style="padding: var(--space-1) 0; text-align: left">
                        {error}
                    </State>
                {/if}
                <button
                    class="primary"
                    type="submit"
                    disabled={submitting || newPassword.length < 12 || !confirmPassword}
                >
                    {submitting ? 'Saving…' : 'Set new password'}
                </button>
            </form>
        {/if}
    </div>
</div>

<style>
    .login-wrap {
        min-height: 100vh;
        display: flex;
        align-items: center;
        justify-content: center;
    }
    .login-panel {
        width: 340px;
    }
    .login-panel .brand {
        padding: 0 0 var(--space-3);
        border-bottom: var(--border-width-sm) solid var(--border);
        margin-bottom: var(--space-4);
    }
    .login-panel .brand .name {
        font-size: var(--font-size-2xl);
        font-weight: var(--font-weight-bold);
        letter-spacing: var(--letter-spacing-sm);
    }
    .login-panel .brand .tag {
        color: var(--text-faint);
        font-size: var(--font-size-3xs);
        margin-top: var(--space-1);
    }
    form {
        display: flex;
        flex-direction: column;
        gap: var(--space-3);
    }
    label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    input[type='password'] {
        background: var(--bg-raised);
        border: var(--border-width-sm) solid var(--border-input);
        color: var(--text);
        border-radius: var(--radius-xl);
        padding: var(--space-2);
        font-size: var(--font-size-md);
        outline: none;
    }
    input[readonly] {
        color: var(--text-faint);
    }
    .hint {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin: 0 0 var(--space-3);
    }
    form .hint {
        margin: -4px 0 0;
    }
</style>
