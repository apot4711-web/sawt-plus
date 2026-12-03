package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/apot4711-web/sawt-plus/internal/desktop"
)

// runDesktop manages the Linux desktop shortcuts.
func runDesktop(args []string) int {
	action := "status"
	if len(args) > 0 && !strings.HasPrefix(args[0], "-") {
		action = args[0]
	}
	withDesktop := hasFlag(args, "--desktop", "-d")

	binary, err := selfBinary()
	if err != nil {
		fmt.Fprintf(os.Stderr, "sawt: %v\n", err)
		return 1
	}

	switch action {
	case "install", "add":
		res, err := desktop.Install(binary, withDesktop)
		if err != nil {
			fmt.Fprintf(os.Stderr, "desktop install: %v\n", err)
			return 1
		}
		fmt.Printf("Installed %d shortcut(s) and %d icon(s):\n", len(res.Written), len(res.Icons))
		for _, path := range res.Written {
			fmt.Printf("  %s\n", path)
		}
		if !withDesktop {
			fmt.Println("\nTip: add --desktop to also place the shortcuts on the desktop.")
		}
		printWarnings(res.Warnings)
		fmt.Printf("\nThe shortcuts call %s\n", binary)
		fmt.Println("Re-run this command after moving or replacing the binary.")
		return 0

	case "remove", "uninstall", "rm":
		res, err := desktop.Remove()
		if err != nil {
			fmt.Fprintf(os.Stderr, "desktop remove: %v\n", err)
			return 1
		}
		if len(res.Removed) == 0 {
			fmt.Println("Nothing to remove.")
		} else {
			fmt.Printf("Removed %d file(s):\n", len(res.Removed))
			for _, path := range res.Removed {
				fmt.Printf("  %s\n", path)
			}
		}
		printWarnings(res.Warnings)
		return 0

	case "status", "check":
		rep, err := desktop.Check(binary)
		if err != nil {
			fmt.Fprintf(os.Stderr, "desktop status: %v\n", err)
			return 1
		}
		fmt.Printf("binary   %s\n", binary)
		fmt.Printf("menu     %s\n", rep.Paths.Apps)
		fmt.Printf("desktop  %s\n", rep.Paths.Desktop)
		fmt.Println()
		for _, item := range rep.Items {
			state := "ok"
			switch {
			case !item.Present && item.Optional:
				state = "optional"
			case !item.Present:
				state = "missing"
			case !item.UpToDate:
				state = "outdated"
			}
			label := item.Path
			if item.Optional {
				label = filepath.Base(item.Path) + "  (desktop copy)"
			}
			fmt.Printf("  %-9s %s\n", state, label)
		}
		if !rep.OK {
			fmt.Println("\nRun `sawt desktop install` to fix this (add --desktop for the desktop copies).")
			return 1
		}
		return 0

	default:
		fmt.Fprintf(os.Stderr, "unknown desktop action %q (use install, remove, or status)\n", action)
		return 2
	}
}

// selfBinary is the real path of the running executable, so shortcuts keep
// working even when sawt is started through a symlink.
func selfBinary() (string, error) {
	exe, err := os.Executable()
	if err != nil {
		return "", err
	}
	if real, err := filepath.EvalSymlinks(exe); err == nil {
		exe = real
	}
	return filepath.Abs(exe)
}

func printWarnings(warnings []string) {
	for _, w := range warnings {
		fmt.Fprintf(os.Stderr, "warning: %s\n", w)
	}
}
