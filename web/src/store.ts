import { create } from "zustand";
import { persist } from "zustand/middleware";

type Layout = {
  columns: number;
  theme: "system" | "light" | "dark";
  order: string[];
  panel: number;
};
export const useLayout = create<Layout>()(
  persist<Layout>(() => ({ columns: 0, theme: "system", order: [], panel: 300 }), {
    name: "simgleis.layout.v1",
  }),
);
