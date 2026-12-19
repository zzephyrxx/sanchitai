<script setup lang="ts">
import WatermarkSettings from './modules/watermark-settings.vue';

defineOptions({
  name: 'GeneralSettings'
});
</script>

<template>
  <div class="flex-col-stretch gap-16px">
    <WatermarkSettings />
  </div>
</template>

<style scoped></style>
