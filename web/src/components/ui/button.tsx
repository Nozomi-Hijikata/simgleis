import { Button as Primitive } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const variants = cva(
  "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-lg font-medium transition-colors disabled:pointer-events-none [&_svg]:size-4",
  {
    variants: {
      variant: { default: "solid", outline: "outline-btn", ghost: "ghost", danger: "danger" },
      size: { default: "h-9 px-3", icon: "size-9 px-0", sm: "h-8 px-2" },
    },
    defaultVariants: { variant: "outline", size: "default" },
  },
);
export function Button({
  className,
  variant,
  size,
  busy,
  disabled,
  ...props
}: Omit<Primitive.Props, "className"> &
  VariantProps<typeof variants> & {
    className?: string;
    /** Block repeat input without flashing the disabled style during dispatch. */
    busy?: boolean;
  }) {
  return (
    <Primitive
      data-slot="button"
      disabled={disabled || busy}
      className={cn(variants({ variant, size }), disabled && "disabled:opacity-45", className)}
      {...props}
    />
  );
}
