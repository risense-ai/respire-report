<script setup lang="ts">
const emit = defineEmits<{ navigate: [page: 'overview' | 'mail' | 'rules' | 'integrations']; 'start-tour': [] }>()
</script>

<template>
  <div>
    <p class="page-intro">首次安装或换电脑时，按下面的顺序设置。这里可以随时回来查看。</p>
    <div class="panel">
      <h2>跟着界面完成设置</h2>
      <p>按顺序打开各设置页，并高亮当前可操作的区域。可以随时退出，再从这里重新开始。</p>
      <button type="button" class="button primary" @click="emit('start-tour')">开始实操引导</button>
    </div>
    <section class="panel">
      <h2>1. 安装本机后台</h2>
      <p>在总览点击「安装本机后台」，确认显示「后台运行中」。之后关闭设置窗口，后台仍可接收通知。</p>
      <button class="button" @click="emit('navigate', 'overview')">前往总览</button>
    </section>
    <section class="panel">
      <h2>2. 获取授权码并测试邮件</h2>
      <p>在邮箱设置选择发件邮箱服务商，展开「如何获取授权码」，按对应说明申请。填好发件邮箱、授权码和收件邮箱后保存，再预览并发送一封测试邮件，确认收件箱能收到。</p>
      <button class="button" @click="emit('navigate', 'mail')">前往邮箱设置</button>
    </section>
    <section class="panel">
      <h2>3. 设置通知规则</h2>
      <p>在通知规则选择「始终通知」「仅电脑空闲或锁屏时通知」或「关闭通知」。仅离席时通知可设置空闲秒数。按需设置免打扰时段，以及是否在邮件中附上提问和回答，最后点击「保存通知规则」。</p>
      <button class="button" @click="emit('navigate', 'rules')">前往通知规则</button>
    </section>
    <section class="panel">
      <h2>4. 接入工具并完成客户端操作</h2>
      <p>在工具接入选择检测到的客户端，依次点击「准备接入方案」和「应用接入」。可以分别接入多个工具。</p>
      <ul>
        <li><strong>Codex：</strong>使用钩子且显示待信任时，在 Codex CLI 输入 <code>/hooks</code>，审核并仅信任本次新增、指向 AgentNotify 的条目。「本机只读观察」通道的完成通知无需这一步。</li>
        <li><strong>WorkBuddy：</strong>配置写入后，等手头任务结束，从 WorkBuddy 托盘彻底退出，再重新打开以加载配置。</li>
      </ul>
      <p>未发现客户端时，可先打开客户端再重新检测，也可展开高级选项指定安装位置。首次接入仍须通过版本检查。</p>
      <button class="button" @click="emit('navigate', 'integrations')">前往工具接入</button>
    </section>
    <section class="panel">
      <h2>5. 验证一次真实任务</h2>
      <p>选中刚接入的客户端，点击「验证当前接入」。显示正在等待后，到该客户端完成一次新的普通问答，再查看接入结果和收件箱。「按规则跳过」时可检查通知模式和免打扰时段。「SMTP 已接受」时可在收件箱确认最终结果。</p>
    </section>
  </div>
</template>
