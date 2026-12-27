/// <reference types="vite/client" />

declare module "*.vue" {
  import type { DefineComponent } from "vue";
  const component: DefineComponent<{}, {}, any>;
  export default component;
}

declare module "*.mp4" {
  const src: string;
  export default src;
}

declare module "*.webm" {
  const src: string;
  export default src;
}

declare module "virtual:splash-videos" {
  const videos: { webm?: string; mp4?: string };
  export default videos;
}

declare module "virtual:onboarding-videos" {
  const videos: Record<string, string>;
  export default videos;
}
