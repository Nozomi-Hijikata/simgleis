import { Button as Primitive } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const variants = cva(
  "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-lg px-3 h-9 font-medium transition-colors disabled:opacity-45 disabled:pointer-events-none [&_svg]:size-4",
  {
    variants: {
      variant: { default: "solid", outline: "outline-btn", ghost: "ghost", danger: "danger" },
      size: { default: "", icon: "size-9 px-0", sm: "h-8 px-2" },
    },
    defaultVariants: { variant: "outline", size: "default" },
  },
);
export function Button({
  className,
  variant,
  size,
  ...props
}: Omit<Primitive.Props, "className"> & VariantProps<typeof variants> & { className?: string }) {
  return (
    <Primitive
      data-slot="button"
      className={cn(variants({ variant, size }), className)}
      {...props}
    />
  );
}
