import { useId } from "react";

/**
 * 四叶草徽标：四片圆润叶瓣 + 金色花心 + 细茎。
 * 颜色走 CSS 变量，晨露叶雾用翡翠/暖金，深色下自动提亮；也可独立当装饰。
 */
export function Clover({
  size = 28,
  className,
  tone = "color",
}: {
  size?: number;
  className?: string;
  tone?: "color" | "mono";
}) {
  const uid = useId().replace(/:/g, "");
  const grad = `clover-grad-${uid}`;
  const petal = "M0 0C-2.1-4.9-9.4-7.8-12.5-4.4-15.2-1.5-11 3.6 0 1.5Z";
  const petalStyle = tone === "mono" ? { fill: "currentColor" } : { fill: `url(#${grad})` };
  return (
    <svg
      className={`ui-clover${className ? ` ${className}` : ""}`}
      width={size}
      height={size}
      viewBox="0 0 36 36"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      {tone === "color" && (
        <defs>
          <linearGradient id={grad} x1="4" y1="4" x2="28" y2="28" gradientUnits="userSpaceOnUse">
            <stop offset="0" stopColor="var(--clover-a, #8dd9b5)" />
            <stop offset="1" stopColor="var(--clover-b, #289b6c)" />
          </linearGradient>
        </defs>
      )}
      <g transform="translate(18 17.2)">
        <path d={petal} style={petalStyle} transform="rotate(0)" />
        <path d={petal} style={petalStyle} transform="rotate(90)" opacity="0.92" />
        <path d={petal} style={petalStyle} transform="rotate(180)" />
        <path d={petal} style={petalStyle} transform="rotate(270)" opacity="0.92" />
        <path d="M0 0C-3.4-2.3-5.8-4.7-7.2-6.8" stroke="var(--clover-vein, rgba(255,255,255,0.55))" strokeWidth="0.9" strokeLinecap="round" />
        <path d="M0 0C2.4-3.2 4.8-5.4 7.2-6.8" stroke="var(--clover-vein, rgba(255,255,255,0.55))" strokeWidth="0.9" strokeLinecap="round" />
        <path d="M0 0C2 3.2 4.3 5.4 6.8 7.1" stroke="var(--clover-vein, rgba(255,255,255,0.55))" strokeWidth="0.9" strokeLinecap="round" />
        <path d="M0 0C-2.6 2.8-4.6 5.3-6.8 7.1" stroke="var(--clover-vein, rgba(255,255,255,0.55))" strokeWidth="0.9" strokeLinecap="round" />
      </g>
      <path d="M18 19.2c.3 4.5-.6 8.8-2.8 12.2" stroke="var(--clover-stem, #2b8a63)" strokeWidth="1.7" strokeLinecap="round" />
      <circle cx="18" cy="17.2" r="2.9" fill="var(--clover-core, #eac975)" />
      <circle cx="17.2" cy="16.4" r="0.9" fill="rgba(255,255,255,0.7)" />
    </svg>
  );
}
