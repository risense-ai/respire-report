<script setup lang="ts">
import { computed, onMounted, onUnmounted, provide, ref, shallowRef, watch } from 'vue'
import { navigationGuardKey, type PageDraft } from './composables/useUnsavedChanges'
import type { Component } from 'vue'
import { bridge, errorText, STATUS_REFRESH_INTERVAL_MS } from './services/bridge'
import { backgroundStatusKey, createBackgroundStatus } from './composables/useBackgroundStatus'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import Overview from './views/Overview.vue'
import Guide from './views/Guide.vue'
import SetupTour from './components/SetupTour.vue'
import Mail from './views/Mail.vue'
import Integrations from './views/Integrations.vue'
import Rules from './views/Rules.vue'
import History from './views/History.vue'
import Diagnostics from './views/Diagnostics.vue'
import GeneralSettings from './views/GeneralSettings.vue'

type Page = 'guide' | 'overview' | 'mail' | 'integrations' | 'rules' | 'history' | 'diagnostics' | 'general'
const pages: { id: Page; title: string; subtitle: string; component: Component }[] = [
  { id: 'overview', title: '总览', subtitle: '后台与投递状态', component: Overview },
  { id: 'mail', title: '邮箱设置', subtitle: '发件与测试', component: Mail },
  { id: 'integrations', title: '工具接入', subtitle: '检测与预演', component: Integrations },
  { id: 'rules', title: '通知规则', subtitle: '隐私与免打扰', component: Rules },
  { id: 'history', title: '通知记录', subtitle: '最近状态', component: History },
  { id: 'diagnostics', title: '诊断', subtitle: '问题与下一步', component: Diagnostics },
  { id: 'general', title: '通用设置', subtitle: '后台与登录启动', component: GeneralSettings },
  { id: 'guide', title: '使用引导', subtitle: '安装、接入与验证', component: Guide },
]
const icons: Record<Page, string> = { general: 'M12 3v2 M12 19v2 M3 12h2 M19 12h2 M5.6 5.6l1.4 1.4 M17 17l1.4 1.4 M18.4 5.6L17 7 M7 17l-1.4 1.4 M12 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8', guide: 'M5 3h14v18H5z M8 8h8 M8 12h8 M8 16h5', overview: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z', mail: 'M3 5h18v14H3z M3 6l9 7 9-7', integrations: 'M8 3v5 M16 3v5 M6 8h12v4a6 6 0 0 1-12 0z M12 18v3', rules: 'M4 6h16 M4 12h16 M4 18h16 M8 3v6 M16 9v6 M10 15v6', history: 'M4 7a9 9 0 1 1-1 7 M4 3v5h5 M12 7v5l3 2', diagnostics: 'M9 3h6 M12 3v4 M5 12a7 7 0 1 0 14 0a7 7 0 0 0-14 0 M12 9v4 M12 16h.01' }
const active = ref<Page>('overview')
const draft = shallowRef<PageDraft | null>(null)
const leaveDialog = ref<HTMLDialogElement | null>(null)
const pendingAction = shallowRef<(() => void | Promise<void>) | null>(null)
const leaving = shallowRef(false)
const leaveError = shallowRef('')
const navigationBlocked = shallowRef(false)
const draftBusy = computed(() => draft.value?.busy() ?? false)
watch(draftBusy, busy => {
  // 当前操作结束后清除本次离开提示，避免下一次操作沿用旧警告。
  if (!busy) navigationBlocked.value = false
}, { flush: 'sync' })
const canSave = computed(() => !!draft.value?.save)
const changedFields = computed(() => draft.value?.changes?.() ?? ['当前页面输入'])
function requestAction(action: () => void | Promise<void>) {
  if (leaving.value || pendingAction.value) return
  // 保存或读取期间留在当前页，提示随操作结束消失。
  if (draftBusy.value) {
    navigationBlocked.value = true
    return
  }
  if (!draft.value?.dirty()) { void Promise.resolve().then(action).catch(e => { runtimeMessage.value = errorText(e) }); return }
  pendingAction.value = action; leaveError.value = ''; runtimeMessage.value = ''; leaveDialog.value?.showModal()
}
function cancelLeave() { if (leaving.value) return; pendingAction.value = null; leaveError.value = ''; leaveDialog.value?.close() }
async function resolveLeave(save: boolean) {
  if (!pendingAction.value || leaving.value) return
  leaving.value = true; leaveError.value = ''; runtimeMessage.value = ''
  try {
    if (save && (!draft.value?.save || !await draft.value.save())) { leaveError.value = '未能保存，草稿仍保留在当前页面。请继续编辑并检查提示。'; return }
    if (!save) draft.value?.discard()
    const action = pendingAction.value; pendingAction.value = null; leaveDialog.value?.close(); await action()
  } catch {
    if (leaveDialog.value?.open) leaveError.value = '操作未完成，草稿仍保留。可继续编辑后重试。'
    else runtimeMessage.value = '离开操作未完成，请重试。'
  }
  finally { leaving.value = false }
}
const tourSeenKey = 'agentnotify-setup-tour-seen'
const tourIndex = shallowRef<number | null>(null)
const tourSteps = [
  { page: 'overview', title: '安装本机后台', description: '点击「安装本机后台」或「启动后台」。确认后台运行后，进入下一步。', targets: ['background-install', 'background-start', 'background'] },
  { page: 'mail', title: '填写发件与收件信息', description: '选择服务商，展开「如何获取授权码」，填写三个字段后点击「保存邮箱设置」。', targets: ['mail-settings'] },
  { page: 'mail', title: '验证邮箱', description: '点击「预览测试邮件」，核对收件地址后再发送，并在收件箱确认。', targets: ['mail-test-result', 'mail-test-confirm', 'mail-test', 'mail-settings'] },
  { page: 'rules', title: '设置通知规则', description: '选择通知时机，按需调整免打扰和邮件正文，再点击「保存通知规则」。', targets: ['notification-mode'] },
  { page: 'integrations', title: '接入 Codex 或 WorkBuddy', description: '选中工具，准备方案并应用。Codex 若提示待信任，在 CLI 用 /hooks 审核。WorkBuddy 应从托盘退出再打开。', targets: ['integration-apply', 'integration-result', 'integration-prepare', 'integration-list'] },
  { page: 'integrations', title: '验证当前接入', description: '选中已接入的工具，点击「验证当前接入」。界面开始等待后，再去客户端完成一轮普通问答。', targets: ['integration-verify', 'integration-list'] },
] as const
const currentTour = computed(() => tourIndex.value === null ? null : tourSteps[tourIndex.value])
const tourStepNumber = computed(() => (tourIndex.value ?? 0) + 1)

function showTourStep(index: number) {
  const step = tourSteps[index]
  if (!step) return
  const show = () => { active.value = step.page; tourIndex.value = index }
  if (active.value === step.page) show()
  else requestAction(show)
}

function offerFirstUseTour() {
  if (active.value !== 'overview' || tourIndex.value !== null) return
  // 仅由总览确认全新数据目录后触发，已有安装可从说明页手动打开。
  try { if (localStorage.getItem(tourSeenKey)) return } catch { return }
  showTourStep(0)
}

function closeTour() {
  if (tourIndex.value === null) return
  tourIndex.value = null
  try { localStorage.setItem(tourSeenKey, '1') } catch { /* 本次退出仍生效。 */ }
}

function advanceTour(offset: number) {
  if (tourIndex.value === null) return
  const next = tourIndex.value + offset
  if (next === tourSteps.length) closeTour()
  else showTourStep(next)
}

function navigate(page: Page) {
  if (page === active.value) return
  if (tourIndex.value !== null) {
    // 页面内的快捷入口也能继续引导，并定位到对应的设置步骤。
    const step = page === 'mail' && active.value === 'integrations'
      ? 2
      : tourSteps.findIndex(item => item.page === page)
    if (step >= 0) {
      showTourStep(step)
      return
    }
  }
  requestAction(() => { closeTour(); active.value = page })
}
provide(navigationGuardKey, {
  register(value) { draft.value = value; return () => { if (draft.value === value) draft.value = null } },
  request: requestAction,
})

const background = createBackgroundStatus(bridge, errorText)
provide(backgroundStatusKey, background)
const { health, healthError, refresh: refreshHealth, refreshAfterChange } = background
const desktopInfo = ref<Awaited<ReturnType<typeof bridge.desktopInfo>> | null>(null)
const runtimeMessage = ref('')
const trayNotice = ref('')
const unlisteners: UnlistenFn[] = []
let disposed = false
async function loadDesktopInfo() {
  try { desktopInfo.value = await bridge.desktopInfo(); if (desktopInfo.value.runtime_issue) runtimeMessage.value = errorText(desktopInfo.value.runtime_issue) }
  catch (e) { runtimeMessage.value = errorText(e) }
}
async function subscribeToTray() {
  const registrations = await Promise.allSettled([
    listen('agentnotify-close-requested', () => requestAction(() => bridge.confirmClose())),
    listen('agentnotify-quit-requested', () => requestAction(() => bridge.confirmQuit())),
    listen('agentnotify-config-changed', () => { trayNotice.value = '托盘已更新通知规则。当前未保存修改已保留；重新载入会丢弃它们，请先决定是否保留。'; void refreshAfterChange() }),
    listen('agentnotify-background-changed', () => { void refreshAfterChange() }),
    listen<{ code: string }>('agentnotify-runtime-error', event => { runtimeMessage.value = errorText(event.payload.code) }),
  ])
  for (const registration of registrations) {
    if (registration.status === 'fulfilled') { if (disposed) registration.value(); else unlisteners.push(registration.value) }
    else runtimeMessage.value = '无法接收托盘状态变化，请重新打开设置窗口。'
  }
  if (!disposed && registrations.every(result => result.status === 'fulfilled')) {
    try { await bridge.desktopReady() } catch (e) { runtimeMessage.value = errorText(e) }
  }
}
let timer: ReturnType<typeof setInterval> | undefined
onMounted(() => { void refreshHealth(); void loadDesktopInfo(); void subscribeToTray(); timer = setInterval(refreshHealth, STATUS_REFRESH_INTERVAL_MS) })
onUnmounted(() => { disposed = true; if (timer) clearInterval(timer); for (const unlisten of unlisteners) unlisten() })
</script>

<template>
  <dialog ref="leaveDialog" class="unsaved-dialog" @cancel.prevent="cancelLeave">
    <h2>有未保存的修改</h2><p>{{ canSave ? '保存后离开，或放弃本页修改。' : '本页输入尚未应用，离开将放弃这些修改。' }}继续编辑会保留当前内容。</p>
    <p class="small">修改项：{{ changedFields.join('、') }}</p>
    <p v-if="leaveError" class="callout error" role="alert">{{ leaveError }}</p>
    <div class="actions"><button class="button" :disabled="leaving" autofocus @click="cancelLeave">继续编辑</button><button class="button" :disabled="leaving" @click="resolveLeave(false)">放弃并离开</button><button v-if="canSave" class="button primary" :disabled="leaving" @click="resolveLeave(true)">{{ leaving ? '保存中…' : '保存并离开' }}</button></div>
  </dialog>
  <div class="shell">
    <aside class="sidebar">
      <div class="brand"><span class="brand-mark" aria-hidden="true">A</span><div><strong>AgentNotify</strong><small>本机任务邮件通知</small></div></div>
      <nav aria-label="主要页面">
        <button v-for="page in pages" :key="page.id" class="nav-item" :class="{ selected: active === page.id }" :aria-current="active === page.id ? 'page' : undefined" @click="navigate(page.id)">
          <svg class="nav-icon" viewBox="0 0 24 24" aria-hidden="true"><path :d="icons[page.id]" /></svg><span>{{ page.title }}</span>
        </button>
      </nav>
      <p class="sidebar-note">任务结束，及时知晓。<br />关闭窗口后可从系统托盘打开。</p>
    </aside>
    <div class="workspace">
      <header class="topbar">
        <div><span class="eyebrow">设置 / {{ pages.find(p => p.id === active)?.title }}</span><h1>{{ pages.find(p => p.id === active)?.title }}</h1></div>
        <div class="backend-state" :class="health?.daemon === 'running' && !healthError ? 'is-running' : 'is-attention'" role="status">
          <span class="state-dot" aria-hidden="true"></span>
          {{ !health && !healthError ? '正在读取后台状态…' : !health || healthError || health?.daemon === 'unknown' || health?.daemon === 'unavailable' ? '后台状态未确认' : health?.daemon === 'running' ? '后台运行中' : '后台未运行' }}
        </div>
      </header>
      <main id="settings-content">
        <div v-if="navigationBlocked" class="callout" role="status">
          当前操作尚未完成，请稍候再离开。 <button class="text-button" @click="navigationBlocked = false">收起</button>
        </div>
        <div v-if="runtimeMessage" class="callout error" role="alert">{{ runtimeMessage }} <button class="text-button" @click="runtimeMessage = ''">收起</button></div><div v-if="trayNotice" class="callout" role="status">{{ trayNotice }} <button class="text-button" @click="trayNotice = ''">知道了</button></div><component :is="pages.find(p => p.id === active)?.component" :key="active" @changed="refreshAfterChange" @navigate="navigate" @start-tour="showTourStep(0)" @first-use="offerFirstUseTour" />
      </main>
      <SetupTour v-if="currentTour" :title="currentTour.title" :description="currentTour.description" :targets="currentTour.targets" :step="tourStepNumber" :total="tourSteps.length" @previous="advanceTour(-1)" @next="advanceTour(1)" @close="closeTour" />
      <footer class="footer"><span class="app-version">AgentNotify {{ desktopInfo ? `v${desktopInfo.version} · ${desktopInfo.build_id}` : '· 版本未读取' }}</span><details v-if="desktopInfo" class="runtime-details"><summary>运行信息</summary><div class="runtime-popover"><p><strong>程序位置</strong><span class="mono">{{ desktopInfo.executable }}</span></p><p><strong>数据位置</strong><span class="mono">{{ desktopInfo.data_dir }}</span></p></div></details></footer>
    </div>
  </div>
</template>
