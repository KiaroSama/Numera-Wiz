import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "Numera Wiz",
  description: "GPU-accelerated media studio, timeline editor, and FFmpeg 9.1 workbench.",
  icons: {
    icon: "/numera-wiz.png",
  },
};

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html lang="en" data-theme="dark" data-theme-transition="none" suppressHydrationWarning>
      <body className="select-none overflow-hidden antialiased">{children}</body>
    </html>
  );
}
