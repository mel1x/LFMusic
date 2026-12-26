<script setup lang="ts">
import { onMounted, computed, ref } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { useSettings, type SettingKey } from '../../composables/useSettings';
import { useDownloads } from '../../composables/useDownloads';
import { useI18n } from '../../composables/useI18n';
import { isAndroidRuntime } from '../../composables/usePlatform';
import SettingsShell from '../../components/SettingsShell.vue';
import SettingToggle from '../../components/SettingToggle.vue';
import ConfirmModal from '../../components/ConfirmModal.vue';
import FolderIcon from '../../components/Icons/FolderIcon.vue';

const { t } = useI18n();
const { settings, settingItems, load, save } = useSettings();
const {
    tools,
    toolsLoaded,
    dlSettings,
    downloadsDir,
    refreshTools,
    checkUpdates,
    installTools,
    removeTools,
    saveSettings,
    setDownloadsDir,
} = useDownloads();

const isAndroid = isAndroidRuntime();

const externalKeys: SettingKey[] = ['external_album_order', 'external_supplement_missing', 'external_complete_artists', 'external_track_covers', 'external_artist_avatars', 'show_downloads_page'];
const externalItems = computed(() => {
    const keys: SettingKey[] = [...externalKeys];
    if (settings.value.show_downloads_page && !isAndroid) keys.push('download_discovery');
    return keys.map(key => settingItems.find(i => i.key === key)!);
});

const networkSourceKeys: SettingKey[] = ['external_album_order', 'external_supplement_missing', 'external_complete_artists', 'external_track_covers', 'external_artist_avatars'];

async function toggle(key: SettingKey) {
    settings.value[key] = !settings.value[key];
    await save();
    if (networkSourceKeys.includes(key)) {
        invoke('external_prepare').catch(() => {});
    }
}

const info = computed(() => tools.value.info);
const toolError = ref<string | null>(null);
const busy = computed(() => tools.value.busy);
const required = computed(() => info.value.ytdlp.installed && info.value.deno.installed);
const anyManaged = computed(() => info.value.ytdlp.managed || info.value.deno.managed || info.value.ffmpeg.managed);
const anyMissing = computed(() => !info.value.ytdlp.installed || !info.value.deno.installed || !info.value.ffmpeg.installed);
const updateAvailable = computed(() =>
    (info.value.ytdlp.managed && info.value.ytdlp.update_available) || (info.value.deno.managed && info.value.deno.update_available),
);

type ToolsStateKind = 'busy' | 'missing' | 'update' | 'ok';
const stateKind = computed<ToolsStateKind>(() => {
    if (busy.value) return 'busy';
    if (!required.value) return 'missing';
    if (updateAvailable.value) return 'update';
    return 'ok';
});
const stateLabel = computed(() => ({
    busy: t('downloads.tools.stateBusy'),
    missing: t('downloads.tools.stateMissing'),
    update: t('downloads.tools.stateUpdate'),
    ok: t('downloads.tools.stateReady'),
})[stateKind.value]);

const cells = computed(() => [
    { name: 'yt-dlp', ...info.value.ytdlp },
    { name: 'Deno', ...info.value.deno },
    { name: 'ffmpeg', ...info.value.ffmpeg },
]);
const VER_MAX = 16;
function shortVer(v: string): string {
    return v.length > VER_MAX ? v.slice(0, VER_MAX) + '...' : v;
}

const detail = computed(() => {
    if (toolError.value || tools.value.error) return toolError.value || tools.value.error;
    if (tools.value.progress) return tools.value.progress.message;
    return t('downloads.tools.desc');
});

const confirmOpen = ref(false);
async function runInstall() {
    confirmOpen.value = false;
    toolError.value = null;
    try { await installTools(); } catch (e) { toolError.value = String(e); }
}
const checking = ref(false);
async function onCheck() {
    if (checking.value || busy.value) return;
    checking.value = true;
    toolError.value = null;
    try { await checkUpdates(true); } finally { checking.value = false; }
}
async function onRemove() {
    if (busy.value) return;
    toolError.value = null;
    try { await removeTools(); } catch (e) { toolError.value = String(e); }
}
async function toggleAutoUpdate() {
    try { await saveSettings({ auto_update: !dlSettings.value.auto_update }); } catch (e) { toolError.value = String(e); }
}

const folderBusy = ref(false);
const folderFellBack = ref(false);
const folderError = ref<string | null>(null);
const folderDisplay = computed(() => (downloadsDir.value || '').replace(/\\/g, '/'));

function norm(p: string): string {
    return p.replace(/[\\/]+$/, '').replace(/\\/g, '/').toLowerCase();
}

async function chooseDownloadFolder() {
    if (folderBusy.value) return;
    folderError.value = null;
    folderFellBack.value = false;
    let picked: string | null = null;
    try {
        const res = await open({ directory: true, multiple: false });
        picked = typeof res === 'string' ? res : null;
    } catch (e) {
        folderError.value = String(e);
        return;
    }
    if (!picked) return;
    folderBusy.value = true;
    try {
        const resolved = await setDownloadsDir(picked);
        folderFellBack.value = norm(resolved) !== norm(picked);
    } catch (e) {
        folderError.value = String(e);
    } finally {
        folderBusy.value = false;
    }
}

async function resetDownloadFolder() {
    if (folderBusy.value) return;
    folderError.value = null;
    folderFellBack.value = false;
    folderBusy.value = true;
    try {
        await setDownloadsDir(null);
    } catch (e) {
        folderError.value = String(e);
    } finally {
        folderBusy.value = false;
    }
}

async function openDownloadFolder() {
    if (!downloadsDir.value) return;
    try {
        await invoke('open_folder_in_explorer', { path: downloadsDir.value });
    } catch (e) {
        console.error('Не удалось открыть папку:', e);
    }
}

onMounted(async () => {
    await load();
    if (isAndroid) return;
    try {
        await refreshTools();
        await checkUpdates();
    } catch {}
});
</script>

<template>
    <SettingsShell
        title="Внешние источники"
    >
        <div class="settingsBlock">
            <SettingToggle
                v-for="item in externalItems"
                :key="item.key"
                :item="item"
                :checked="settings[item.key]"
                :phoneHidden="item.key === 'show_downloads_page'"
                @toggle="toggle(item.key)"
            />
        </div>

        <Transition name="dlZone">
        <div v-if="settings.show_downloads_page && !isAndroid" class="dlZone">
            <h2 class="sectionTitle">{{ t('downloads.folder.sectionTitle') }}</h2>
            <div class="dlFolder">
                <div class="dlFolderRow">
                    <button
                        class="dlFolderTile"
                        type="button"
                        v-tooltip="t('downloads.folder.open')"
                        @click="openDownloadFolder"
                    >
                        <FolderIcon />
                    </button>
                    <div class="dlFolderInfo">
                        <div class="dlFolderPath" v-truncate>{{ folderDisplay }}</div>
                        <div class="dlFolderHint">{{ t('downloads.folder.desc') }}</div>
                    </div>
                    <div class="dlFolderActions">
                        <button
                            class="actBtn primary"
                            :class="{ loading: folderBusy }"
                            :disabled="folderBusy"
                            @click="chooseDownloadFolder"
                        >
                            <span class="btnLabel">{{ t('downloads.folder.choose') }}</span>
                            <span class="miniSpinner btnSpinner" aria-hidden="true"></span>
                        </button>
                        <button
                            class="actBtn ghost"
                            :disabled="folderBusy"
                            @click="resetDownloadFolder"
                            v-tooltip="t('downloads.folder.resetTooltip')"
                        >{{ t('downloads.folder.reset') }}</button>
                    </div>
                </div>
                <Transition name="noteSlide">
                    <p v-if="folderFellBack" class="dlWarn">{{ t('downloads.folder.fallback') }}</p>
                    <p v-else-if="folderError" class="dlWarn">{{ folderError }}</p>
                </Transition>
            </div>

            <h2 class="sectionTitle">{{ t('downloads.tools.sectionTitle') }}</h2>
            <div v-if="!toolsLoaded" class="unifiedPanel skeletonPanel" aria-hidden="true">
                <div class="panelSection">
                    <div class="skelRow">
                        <span class="skel" style="width: 210px; height: 15px;"></span>
                        <span class="skel skelPill" style="width: 88px; height: 26px; margin-left: auto;"></span>
                    </div>
                    <span class="skel" style="width: 55%; height: 11px; margin-top: 11px;"></span>
                    <div class="skelRow" style="margin-top: 16px; gap: 6px;">
                        <span class="skel skelPill" style="flex: 1; height: 42px;"></span>
                        <span class="skel skelPill" style="flex: 1; height: 42px;"></span>
                        <span class="skel skelPill" style="flex: 1; height: 42px;"></span>
                    </div>
                </div>
            </div>
            <div v-else class="unifiedPanel" :class="stateKind">
                <div class="panelSection depSection">
                    <div class="depTop">
                        <div class="depHead">
                            <h3 class="subTitle">yt-dlp · Deno · ffmpeg</h3>
                            <p class="depDesc" :class="{ isError: !!(toolError || tools.error) }" v-truncate>{{ detail }}</p>
                        </div>
                        <div class="depState" :class="stateKind">
                            <span v-if="stateKind === 'busy'" class="miniSpinner"></span>
                            <span v-else class="stateDot"></span>
                            <span>{{ stateLabel }}</span>
                        </div>
                    </div>

                    <div class="toolRail">
                        <div v-for="c in cells" :key="c.name" class="toolCell" :class="{ on: c.installed, update: c.installed && c.managed && c.update_available }">
                            <span class="toolDot"><span class="toolDotCore"></span></span>
                            <span class="toolName">{{ c.name }}</span>
                            <span
                                v-if="c.installed && c.version"
                                class="toolVer"
                                v-tooltip="(c.version.length > VER_MAX ? c.version : '') + (c.managed ? '' : ` (${t('downloads.tools.system')})`)"
                            >{{ shortVer(c.version) }}</span>
                            <span v-else-if="!c.installed" class="toolVer off">-</span>
                        </div>
                    </div>

                    <Transition name="noteSlide">
                        <div v-if="busy" class="depBar">
                            <span
                                class="depBarFill"
                                :style="tools.progress?.fraction != null ? { width: Math.round(tools.progress.fraction * 100) + '%', animation: 'none' } : undefined"
                            ></span>
                        </div>
                    </Transition>

                    <div class="depActions">
                        <button v-if="anyMissing" class="actBtn primary" :disabled="busy" @click="confirmOpen = true">{{ t('downloads.tools.install') }}</button>
                        <button v-if="updateAvailable" class="actBtn primary" :disabled="busy" @click="runInstall">{{ t('downloads.tools.update') }}</button>
                        <button
                            v-if="info.ytdlp.installed"
                            class="actBtn ghost checkBtn"
                            :class="{ checking }"
                            :disabled="busy || checking"
                            @click="onCheck"
                        >
                            <span class="checkLabels">
                                <span class="checkLabel">{{ t('downloads.tools.check') }}</span>
                                <span class="checkLabel busy"><span class="miniSpinner"></span>{{ t('downloads.tools.checking') }}</span>
                            </span>
                        </button>
                        <button
                            class="actBtn ghost danger"
                            :disabled="busy || !anyManaged"
                            v-tooltip="t('downloads.tools.removeTooltip')"
                            @click="onRemove"
                        >{{ t('downloads.tools.remove') }}</button>
                    </div>
                    <div class="autoUpdateRow">
                        <SettingToggle
                            compact
                            :item="{ label: t('downloads.tools.autoUpdate'), description: t('downloads.tools.autoUpdateDesc') }"
                            :checked="dlSettings.auto_update"
                            @toggle="toggleAutoUpdate"
                        />
                    </div>
                </div>
            </div>
            <p class="regionNote">{{ t('downloads.vpnNote') }}</p>
        </div>
        </Transition>

        <ConfirmModal
            :open="confirmOpen"
            :title="t('downloads.setup.confirmTitle')"
            :message="t('downloads.setup.confirmText')"
            :confirmText="t('downloads.setup.confirmOk')"
            :cancelText="t('downloads.setup.cancel')"
            @confirm="runInstall"
            @cancel="confirmOpen = false"
        />
    </SettingsShell>
</template>

<style scoped>
.settingsBlock {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-width: 800px;
    width: 100%;
}

.dlZone {
    display: flex;
    flex-direction: column;
    width: 100%;
}
.dlZone-enter-active {
    transition: opacity .32s var(--ease-smooth), transform .32s var(--ease-smooth);
}
.dlZone-leave-active {
    transition: opacity var(--duration-hover) var(--ease-smooth);
}
.dlZone-enter-from {
    opacity: 0;
    transform: translateY(12px);
}
.dlZone-leave-to {
    opacity: 0;
}

.regionNote {
    margin-top: 30px;
    padding-top: 18px;
    max-width: 800px;
    width: 100%;
    border-top: 1px solid hsla(0, 0%, 100%, 0.05);
    font-weight: 500;
    font-size: 12.5px;
    line-height: 1.5;
    color: hsla(var(--accent-h), calc(var(--accent-s) * 0.4), 80%, 0.38);
}

.dlWarn {
    margin: 10px 0 0;
    font-size: 12.5px;
    font-weight: 600;
    line-height: 1.4;
    color: hsla(38, 85%, 72%, 0.95);
}
.noteSlide-enter-active {
    transition: opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth);
}
.noteSlide-leave-active {
    transition: opacity .14s var(--ease-smooth);
}
.noteSlide-enter-from {
    opacity: 0;
    transform: translateY(-4px);
}
.noteSlide-leave-to {
    opacity: 0;
}

.sectionTitle {
    margin-top: 40px;
    margin-bottom: 16px;
    max-width: 800px;
    font-family: "Montserrat", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    font-weight: 800;
    font-size: 19px;
    color: hsla(0, 0%, 100%, 0.92);
}

.dlFolder {
    max-width: 800px;
    width: 100%;
}
.dlFolderRow {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 14px;
    padding: 12px 16px 12px 12px;
    border-radius: 18px;
    background: hsla(0, 0%, 100%, 0.028);
    transition: background-color var(--duration-hover) var(--ease-smooth);
}
.dlFolderRow:hover {
    background: hsla(0, 0%, 100%, 0.04);
}
.dlFolderTile {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 42px;
    height: 42px;
    border-radius: 13px;
    cursor: pointer;
    color: hsla(var(--accent-h), calc(var(--accent-s) * 0.6), 78%, 0.8);
    background: hsla(var(--accent-h), var(--accent-s), 62%, 0.1);
    transition: background-color var(--duration-hover) var(--ease-smooth), color var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth);
}
.dlFolderTile:hover {
    color: hsla(var(--accent-h), calc(var(--accent-s) * 0.5), 88%, 1);
    background: hsla(var(--accent-h), var(--accent-s), 62%, 0.16);
    transform: translateY(-1px);
}
.dlFolderTile:active {
    transform: translateY(0) scale(0.96);
    transition-duration: 80ms;
}
.dlFolderInfo {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
}
.dlFolderPath {
    font-family: "JetBrains Mono", "SF Mono", ui-monospace, "Cascadia Code", Consolas, monospace;
    font-size: 13px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: hsla(0, 0%, 100%, 0.9);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.dlFolderHint {
    font-size: 12px;
    font-weight: 500;
    line-height: 1.4;
    color: hsla(var(--accent-h), calc(var(--accent-s) * 0.4), 80%, 0.45);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.dlFolderActions {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
}

.hintFade-enter-active,
.hintFade-leave-active {
    transition: opacity .14s var(--ease-smooth);
}
.hintFade-enter-from,
.hintFade-leave-to {
    opacity: 0;
}

.miniSpinner {
    flex-shrink: 0;
    width: 13px;
    height: 13px;
    border-radius: 50%;
    border: 2px solid hsla(0, 0%, 100%, 0.15);
    border-top-color: hsla(var(--accent-h), var(--accent-s), 70%, 0.95);
    animation: spin 0.8s linear infinite;
}
@keyframes spin {
    to { transform: rotate(360deg); }
}

.unifiedPanel {
    max-width: 800px;
    width: 100%;
    border-radius: 24px;
    background: hsla(0, 0%, 100%, 0.028);
    overflow: hidden;
}
.unifiedPanel.missing,
.unifiedPanel.update {
    background:
        linear-gradient(180deg, hsla(var(--accent-h), var(--accent-s), 50%, 0.07), hsla(0, 0%, 100%, 0.028) 70px),
        hsla(0, 0%, 100%, 0.028);
}
.unifiedPanel:not(.skeletonPanel) > * {
    animation: panelRise .4s cubic-bezier(0.16, 1, 0.3, 1) backwards;
}
.unifiedPanel:not(.skeletonPanel) > *:nth-child(2) { animation-delay: .04s; }
.unifiedPanel:not(.skeletonPanel) > *:nth-child(3) { animation-delay: .07s; }
.unifiedPanel:not(.skeletonPanel) > *:nth-child(4) { animation-delay: .1s; }
.unifiedPanel:not(.skeletonPanel) > *:nth-child(5) { animation-delay: .13s; }
.unifiedPanel:not(.skeletonPanel) > *:nth-child(6) { animation-delay: .16s; }
@keyframes panelRise {
    from {
        opacity: 0;
        transform: translateY(7px);
    }
    to {
        opacity: 1;
        transform: none;
    }
}
.panelSection {
    padding: 18px 20px 16px;
}
.panelDivider {
    height: 1px;
    margin: 0 20px;
    background: hsla(0, 0%, 100%, 0.05);
}

.skeletonPanel {
    min-height: 168px;
}
.skelRow {
    display: flex;
    align-items: center;
    gap: 8px;
}
.skel {
    display: block;
    border-radius: 7px;
    background: linear-gradient(
        90deg,
        hsla(0, 0%, 100%, 0.04) 25%,
        hsla(0, 0%, 100%, 0.085) 50%,
        hsla(0, 0%, 100%, 0.04) 75%
    );
    background-size: 200% 100%;
    animation: shimmer 1.4s linear infinite;
}
.skelPill {
    border-radius: 999px;
}
@keyframes shimmer {
    from { background-position: 200% 0; }
    to { background-position: -200% 0; }
}

.depTop {
    display: flex;
    flex-direction: row;
    align-items: flex-start;
    gap: 16px;
}
.depHead { flex: 1; min-width: 0; }
.subTitle {
    margin: 0;
    font-family: "Montserrat", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    font-weight: 800;
    font-size: 15px;
    color: hsla(0, 0%, 100%, 0.95);
}
.subDesc {
    margin: 5px 0 0;
    font-size: 12px;
    font-weight: 500;
    line-height: 1.45;
    color: hsla(var(--accent-h), calc(var(--accent-s) * 0.4), 80%, 0.45);
}
.depDesc {
    margin: 4px 0 0;
    font-size: 12.5px;
    font-weight: 500;
    line-height: 1.4;
    color: hsla(var(--accent-h), calc(var(--accent-s) * 0.4), 80%, 0.5);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.depState {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 5px 11px 5px 9px;
    border-radius: 999px;
    background: hsla(0, 0%, 100%, 0.05);
    font-size: 11.5px;
    font-weight: 700;
    color: hsla(0, 0%, 100%, 0.6);
    white-space: nowrap;
    transition: color var(--duration-hover) var(--ease-smooth), background-color var(--duration-hover) var(--ease-smooth);
}
.stateDot {
    flex-shrink: 0;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background-color: hsla(0, 0%, 100%, 0.3);
    transition: background-color var(--duration-hover) var(--ease-smooth);
}
.depState.ok { color: hsla(145, 55%, 70%, 0.95); background: hsla(145, 45%, 45%, 0.12); }
.depState.ok .stateDot { background-color: hsla(145, 60%, 55%, 0.95); }
.depState.update { color: hsla(38, 90%, 70%, 1); background: hsla(38, 85%, 50%, 0.14); cursor: help; }
.depState.update .stateDot {
    background-color: hsla(38, 90%, 58%, 0.95);
    animation: dotPulse 2.2s var(--ease-smooth-in-out) infinite;
}
.depState.missing { color: hsla(0, 0%, 100%, 0.5); }
.depState.missing .stateDot { background-color: hsla(0, 0%, 100%, 0.28); }
@keyframes dotPulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.4; }
}

.toolRail {
    display: flex;
    flex-direction: row;
    margin-top: 14px;
    border-radius: 13px;
    background: hsla(0, 0%, 0%, 0.16);
    overflow: hidden;
}
.toolCell {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
}
.toolCell + .toolCell {
    border-left: 1px solid hsla(0, 0%, 100%, 0.05);
}
.toolDot {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1px hsla(0, 0%, 100%, 0.14);
    transition: box-shadow var(--duration-hover) var(--ease-smooth);
}
.toolDotCore {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background-color: hsla(0, 0%, 100%, 0.22);
    transition: background-color var(--duration-hover) var(--ease-smooth);
}
.toolCell.on .toolDot {
    box-shadow: inset 0 0 0 1px hsla(145, 50%, 55%, 0.4);
}
.toolCell.on .toolDotCore {
    background-color: hsla(145, 60%, 55%, 0.95);
    animation: dotPop .35s var(--ease-smooth);
}
@keyframes dotPop {
    0% { transform: scale(0.4); }
    60% { transform: scale(1.35); }
    100% { transform: scale(1); }
}
.toolCell.update .toolDot {
    box-shadow: inset 0 0 0 1px hsla(38, 85%, 55%, 0.4);
}
.toolCell.update .toolDotCore {
    background-color: hsla(38, 90%, 58%, 0.95);
}
.toolName {
    font-family: "JetBrains Mono", "SF Mono", ui-monospace, "Cascadia Code", Consolas, monospace;
    font-size: 12.5px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: hsla(0, 0%, 100%, 0.45);
    transition: color var(--duration-hover) var(--ease-smooth);
    white-space: nowrap;
}
.toolCell.on .toolName { color: hsla(0, 0%, 100%, 0.9); }
.toolVer {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: hsla(0, 0%, 100%, 0.35);
}
.toolVer.off { color: hsla(0, 0%, 100%, 0.2); }

.depBar {
    position: relative;
    height: 2px;
    margin-top: 14px;
    border-radius: 999px;
    overflow: hidden;
    background: hsla(0, 0%, 100%, 0.08);
}
.depBarFill {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 38%;
    border-radius: inherit;
    background: hsla(var(--accent-h), min(calc(var(--accent-s) + 14% * var(--accent-k, 1)), 100%), 66%, 0.95);
    animation: depSlide 1.2s var(--ease-smooth-in-out) infinite;
}
@keyframes depSlide {
    0% { transform: translateX(-110%); }
    100% { transform: translateX(330%); }
}

.depActions {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    margin-top: 16px;
}

.actBtn {
    cursor: pointer;
    position: relative;
    padding: 9px 18px;
    border-radius: 999px;
    font-size: 13px;
    font-weight: 700;
    transition: background-color var(--duration-hover) var(--ease-smooth), color var(--duration-hover) var(--ease-smooth), opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth);
}
.actBtn:disabled {
    cursor: default;
    opacity: 0.35;
}
.actBtn:not(:disabled):active {
    transform: scale(0.97);
    transition-duration: 80ms;
}
.actBtn.primary {
    color: hsla(var(--accent-h), var(--accent-s), 18%, 1);
    background-color: hsla(0, 0%, 100%, 0.95);
}
.actBtn.primary:not(:disabled):hover {
    background-color: #fff;
    transform: translateY(-1px);
}
.actBtn.primary:not(:disabled):active {
    transform: translateY(0) scale(0.97);
}
.actBtn.ghost {
    color: hsla(0, 0%, 100%, 0.6);
    background-color: hsla(0, 0%, 100%, 0.05);
}
.actBtn.ghost:not(:disabled):hover {
    color: hsla(0, 0%, 100%, 0.9);
    background-color: hsla(0, 0%, 100%, 0.1);
}
.actBtn.ghost.danger { color: hsla(2, 60%, 72%, 0.85); }
.actBtn.ghost.danger:not(:disabled):hover {
    color: hsla(2, 72%, 80%, 1);
    background-color: hsla(2, 60%, 50%, 0.16);
}
.actBtn .btnLabel {
    opacity: 1;
    transition: opacity var(--duration-hover) var(--ease-smooth);
}
.actBtn.loading .btnLabel {
    opacity: 0;
}
/* Centered via negative margins: the spin animation owns transform. */
.actBtn .btnSpinner {
    position: absolute;
    top: 50%;
    left: 50%;
    margin: -6.5px 0 0 -6.5px;
    opacity: 0;
    pointer-events: none;
    transition: opacity var(--duration-hover) var(--ease-smooth);
}
.actBtn.loading .btnSpinner {
    opacity: 1;
}

.checkBtn .checkLabels {
    display: grid;
    align-items: center;
    justify-items: center;
}
.checkBtn .checkLabel {
    grid-area: 1 / 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    white-space: nowrap;
}
.checkBtn .checkLabel.busy { visibility: hidden; }
.checkBtn.checking .checkLabel:not(.busy) { visibility: hidden; }
.checkBtn.checking .checkLabel.busy { visibility: visible; }

.statusRow {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 12px;
}
.statusLine {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
}
.statusText {
    min-width: 0;
    font-size: 13px;
    font-weight: 700;
    color: hsla(0, 0%, 100%, 0.85);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    transition: color var(--duration-hover) var(--ease-smooth);
}
.rowActions {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
}
.panelSection.valid .stateDot { background-color: hsla(145, 60%, 55%, 0.95); }
.panelSection.valid .statusText { color: hsla(145, 45%, 75%, 0.95); }
.panelSection.invalid .statusText { color: hsla(2, 60%, 74%, 0.92); }
.panelSection.invalid .stateDot { background-color: hsla(2, 70%, 60%, 0.95); }
.panelSection.none .stateDot { background-color: hsla(0, 0%, 100%, 0.28); }

@media (max-width: 768px), (pointer: coarse) and (max-width: 900px), (hover: none) and (max-width: 900px) {
    .settingsBlock,
    .sectionTitle,
    .dlFolder,
    .unifiedPanel,
    .regionNote {
        max-width: none;
    }
    .dlFolderRow { flex-wrap: wrap; }
    .dlFolderActions { flex: 1 0 100%; }
    .dlFolderActions .actBtn { flex: 1; }
    .toolRail { flex-direction: column; }
    .toolCell + .toolCell {
        border-left: none;
        border-top: 1px solid hsla(0, 0%, 100%, 0.05);
    }
    .statusRow { flex-wrap: wrap; }
    .rowActions { flex: 1 0 100%; }
    .depActions { flex-wrap: wrap; }
    .actBtn { flex: 1; padding: 12px 18px; }
}

.autoUpdateRow { margin-top: 10px; }
.depDesc.isError { color: hsla(2, 75%, 74%, 0.95); }
</style>
