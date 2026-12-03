<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { bridge, errorText, STATUS_REFRESH_MINUTES } from '../services/bridge'
import { useUnsavedChanges } from '../composables/useUnsavedChanges'
import { useBackgroundStatus } from '../composables/useBackgroundStatus'
const emit = defineEmits<{ changed: []; navigate: [page: 'guide']; 'first-use': [] }>()
const { health, service, healthError, serviceError, refreshing, changing, refresh, control } = useBackgroundStatus()
const message = ref('')
const error = ref('')
const statusError = computed(() => healthError.value || serviceError.value)
const daemonLabel = computed(() => healthError.value ? '未确认' : !health.value ? '读取中…' : health.value.daemon === 'running' ? '运行中' : health.value.daemon === 'stopped' ? '未运行' : '未确认')
const autostartLabel = computed(() => !service.value ? serviceError.value ? '未确认' : '读取中…' : !service.value.installed ? '未安装' : service.value.autostart == null ? '未确认' : service.value.autostart ? '已开启' : '已关闭')
const queueCounts = computed(() => health.value?.daemon === 'running' && !healthError.value ? health.value.queue_counts : null)
const busy = ref(false)
const mailReady = ref<boolean | null>(null)
const installation = ref<Awaited<ReturnType<typeof bridge.installationInfo>> | null>(null)
const targetDirectory = ref('')
const setupNeeded = computed(() => mailReady.value === false || installation.value?.installed === false)
useUnsavedChanges({ dirty: () => !!targetDirectory.value, busy: () => busy.value, discard: () => { targetDirectory.value = '' } })
async function copyFirstUse() {
  if (!installation.value?.first_use_prompt) return
  try { await navigator.clipboard.writeText(installation.value.first_use_prompt); message.value = '新电脑使用提示词已复制，可交给该电脑上的 Agent 执行。' }
  catch { error.value = '复制失败，请展开提示词并手动复制。' }
}
async function chooseDirectory() {
  if (!installation.value?.can_choose_directory || !targetDirectory.value.trim()) return
  busy.value = true; error.value = ''
  try { await bridge.selectDataDirectory(targetDirectory.value.trim()); targetDirectory.value = '' }
  catch (e) { error.value = errorText(e) }
  finally { busy.value = false }
}
async function loadSetup() {
  const [mailResult, installationResult] = await Promise.allSettled([bridge.loadMail(), bridge.installationInfo()])
  if (mailResult.status === 'fulfilled') mailReady.value = mailResult.value.mail.has_secret && !!mailResult.value.mail.recipient
  if (installationResult.status === 'fulfilled') {
    installation.value = installationResult.value
    if (installation.value.can_choose_directory) emit('first-use')
  }
}
async function act(action: 'install' | 'start' | 'stop' | 'pause' | 'resume') {
  busy.value = true; message.value = ''; error.value = ''
  try { const result = await control(action); message.value = `${action === 'install' ? '后台安装' : action === 'start' ? '后台启动' : action === 'stop' ? '后台停止' : action === 'pause' ? '通知暂停' : '通知恢复'}：${result.code}`; if (action === 'install') await loadSetup() }
  catch (e) { error.value = errorText(e) }
  finally { busy.value = false }
}
onMounted(() => { void loadSetup() })
</script>
<template>
  <div>
    <p class="page-intro">查看通知是否在本机接收、排队与投递。每 {{ STATUS_REFRESH_MINUTES }} 分钟自动刷新，关闭此窗口不会停止独立后台。</p>
    <div v-if="message" class="callout" role="status">{{ message }}</div><div v-if="error || statusError" class="callout error" role="alert">{{ error || statusError }}</div>
    <section v-if="setupNeeded" class="panel">
      <h2>首次使用</h2>
      <p class="muted small">按引导安装后台、测试邮箱、设置通知规则、接入工具并验证真实任务。</p>
      <button class="button primary" @click="emit('navigate', 'guide')">打开使用引导</button>
    </section>
    <details v-if="installation?.can_choose_directory" class="panel"><summary>首次安装：选择数据目录（可选）</summary><p class="muted small">默认目录通常无需调整。仅全新实例可以选择；这不会迁移已有安装或凭据。</p><p class="small">当前目录：{{ installation.data_dir }}</p><div class="form-row"><input v-model.trim="targetDirectory" aria-label="新实例的数据目录" placeholder="完整绝对路径" :disabled="busy" /><button class="button" :disabled="busy || !targetDirectory.trim()" @click="chooseDirectory">使用此目录</button></div></details>
    <details v-if="installation?.first_use_prompt" class="panel"><summary>新电脑使用：让 Agent 协助安装</summary><p class="muted small">可独立复制此提示词，无需本机迁移包。邮箱授权码仅在目标电脑私密输入。</p><button class="button" @click="copyFirstUse">复制新电脑使用提示词</button><details><summary>查看提示词</summary><textarea readonly :value="installation.first_use_prompt" rows="8" aria-label="新电脑使用提示词" style="width:100%" /></details></details>
    <div class="grid">
      <section class="panel" data-tour="background"><h2>本机后台</h2><p class="muted small">{{ !health && !healthError ? '正在读取后台状态…' : daemonLabel === '运行中' ? '正在运行。已接入工具产生的事件会进入本机队列。' : '未确认运行。新事件可能暂存，实时邮件无法保证。' }}</p><div class="metric-row"><div><div class="metric">{{ daemonLabel }}</div><div class="metric-label">当前状态</div></div><div><div class="metric">{{ autostartLabel }}</div><div class="metric-label">{{ serviceError && service ? '登录后启动（上次确认）' : '登录后启动' }}</div></div></div><div class="actions"><button v-if="service && !service.installed && !serviceError" data-tour="background-install" class="button primary" :disabled="busy || changing" @click="act('install')">安装本机后台</button><button v-if="service?.installed && daemonLabel !== '运行中' && (health || healthError)" data-tour="background-start" class="button primary" :disabled="busy || changing" @click="act('start')">启动后台</button><button v-if="daemonLabel === '运行中'" class="button" :disabled="busy || changing" @click="act('pause')">暂停通知</button><button v-if="daemonLabel === '运行中'" class="button" :disabled="busy || changing" @click="act('resume')">恢复通知</button><button v-if="daemonLabel === '运行中'" class="button danger" :disabled="busy || changing" @click="act('stop')">停止后台</button><button class="button" :disabled="busy || changing || refreshing" @click="refresh">{{ refreshing ? '正在刷新…' : '刷新状态' }}</button></div></section>
      <section class="panel"><h2>最近投递流</h2><p class="muted small">这里展示真实队列计数，不推测收件箱是否收到。</p><ol class="timeline"><li><div class="timeline-copy"><strong>收到并排队</strong><small>{{ queueCounts?.queued ?? '—' }} 条等待处理</small></div></li><li><div class="timeline-copy"><strong>等待重试或认证</strong><small>{{ queueCounts?.retry_wait ?? '—' }} 条重试等待 · {{ queueCounts?.auth_blocked ?? '—' }} 条认证受阻</small></div></li><li><div class="timeline-copy"><strong>SMTP 已接受</strong><small>{{ queueCounts?.sent ?? '—' }} 条；仍需自行确认收件箱</small></div></li><li><div class="timeline-copy"><strong>投递结果不确定</strong><small>{{ queueCounts?.delivery_unknown ?? '—' }} 条；默认不会自动再发</small></div></li></ol></section>
    </div>
    <section v-if="health?.issues.length" class="panel"><h2>需要注意</h2><div class="list"><div v-for="issue in health.issues" :key="issue.code" class="list-row"><div><strong>{{ issue.message }}</strong><small class="mono">{{ issue.code }}</small></div></div></div></section>
  </div>
</template>
