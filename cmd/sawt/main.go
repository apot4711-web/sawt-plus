package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/url"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/charmbracelet/log"

	"github.com/apot4711-web/sawt-plus/internal/adb"
	"github.com/apot4711-web/sawt-plus/internal/api"
	"github.com/apot4711-web/sawt-plus/internal/audio"
	"github.com/apot4711-web/sawt-plus/internal/autostart"
	"github.com/apot4711-web/sawt-plus/internal/client"
	"github.com/apot4711-web/sawt-plus/internal/config"
	"github.com/apot4711-web/sawt-plus/internal/daemon"
	"github.com/apot4711-web/sawt-plus/internal/discovery"
	"github.com/apot4711-web/sawt-plus/internal/version"
)

const androidPkg = "com.sawtplus.app"

func main() {
	log.SetOutput(os.Stderr)
	log.SetTimeFormat("15:04:05")
	log.SetReportTimestamp(true)
	os.Exit(run(os.Args[1:]))
}

func run(args []string) int {
	if len(args) == 0 {
		printHelp()
		return 0
	}
	cmd, rest := args[0], args[1:]
	switch cmd {
	case "daemon", "serve":
		return runDaemon(rest)
	case "shutdown", "quit":
		return runShutdown(rest)
	case "web":
		return runWeb(rest)
	case "discover", "scan", "ls":
		return runDiscover(rest)
	case "pair":
		return runPair(rest)
	case "unpair", "forget":
		return runUnpair(rest)
	case "connect", "run":
		return runConnect(rest)
	case "disconnect", "stop":
		return runDisconnect(rest)
	case "status":
		return runStatus(rest)
	case "logs", "log":
		return runLogs(rest)
	case "gain":
		return runGain(rest)
	case "mute":
		return runMute(rest)
	case "audio":
		return runAudio(rest)
	case "doctor":
		return runDoctor(rest)
	case "autotransport", "auto-transport":
		return runAutoTransport(rest)
	case "autostart":
		return runAutostart(rest)
	case "autolaunch", "auto-launch":
		return runAutoLaunch(rest)
	case "adb":
		return runADB(rest)
	case "desktop":
		return runDesktop(rest)
	case "build":
		return runBuild(rest)
	case "install":
		return runInstall(rest)
	case "version", "--version", "-v":
		fmt.Printf("%s %s\n", version.App, version.Version)
		return 0
	case "help", "--help", "-h":
		printHelp()
		return 0
	default:
		fmt.Fprintf(os.Stderr, "unknown command %q\n\n", cmd)
		printHelp()
		return 2
	}
}

// ---------------------------------------------------------------------------
// Daemon lifecycle
// ---------------------------------------------------------------------------

func newDaemon() (*daemon.Daemon, *config.Config, error) {
	cfg, err := config.Load()
	if err != nil {
		return nil, nil, err
	}
	return daemon.New(cfg), cfg, nil
}

func runDaemon(args []string) int {
	lock, err := config.AcquireDaemonLock()
	if err != nil {
		if errors.Is(err, config.ErrDaemonRunning) {
			log.Error("daemon", "err", "another sawt daemon is already running")
		} else {
			log.Error("lock", "err", err)
		}
		return 1
	}
	defer lock.Close()

	d, cfg, err := newDaemon()
	if err != nil {
		log.Error("load config", "err", err)
		return 1
	}
	if logFile := openDaemonLog(); logFile != nil {
		d.SetLogOutput(logFile)
		defer logFile.Close()
	}
	token, err := config.LoadAPIToken()
	if err != nil {
		log.Error("load API token", "err", err)
		return 1
	}
	ctx, cancel := signalContext()
	defer cancel()

	server := api.New(d, log.Default(), token)
	server.SetShutdown(cancel)
	go func() {
		if err := server.Start(ctx, cfg.Daemon.WebAddr); err != nil {
			log.Error("http interface", "err", err)
			cancel()
		}
	}()
	d.Log("info", "sawt %s started", version.Version)
	log.Info("daemon running", "web", "http://"+cfg.Daemon.WebAddr, "log", daemonLogPath())
	d.StartAutoConnect()

	<-ctx.Done()
	d.Shutdown()
	return 0
}

// runShutdown stops a running daemon without starting a new one.
func runShutdown(args []string) int {
	cfg, err := config.Load()
	if err != nil {
		log.Error("load config", "err", err)
		return 1
	}
	token, err := config.LoadAPIToken()
	if err != nil {
		log.Error("load API token", "err", err)
		return 1
	}
	c := client.New(cfg.Daemon.WebAddr, token)
	if !daemonAlive(c) {
		fmt.Println("daemon is not running")
		return 0
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if err := c.Shutdown(ctx); err != nil {
		log.Error("shutdown", "err", err)
		return 1
	}
	fmt.Println("daemon stopped")
	return 0
}

// ensureDaemon returns a client for the running daemon and starts a headless
// daemon in the background when needed (hybrid mode).
func ensureDaemon() (*client.Client, *config.Config, error) {
	return ensureDaemonForce(false)
}

// ensureDaemonForce is ensureDaemon with an explicit start override: with
// force set, the SAWT_NO_AUTOSTART guard is ignored because the user asked
// for the start on the command line.
func ensureDaemonForce(force bool) (*client.Client, *config.Config, error) {
	cfg, err := config.Load()
	if err != nil {
		return nil, nil, err
	}
	token, err := config.LoadAPIToken()
	if err != nil {
		return nil, nil, err
	}
	c := client.New(cfg.Daemon.WebAddr, token)
	if daemonAlive(c) {
		return c, cfg, nil
	}
	if !force && os.Getenv("SAWT_NO_AUTOSTART") == "1" {
		return nil, cfg, errors.New("daemon is not running; start it with: sawt daemon")
	}
	if err := startDaemonBackground(); err != nil {
		return nil, cfg, fmt.Errorf("start daemon: %w", err)
	}
	deadline := time.Now().Add(6 * time.Second)
	for time.Now().Before(deadline) {
		if daemonAlive(c) {
			return c, cfg, nil
		}
		time.Sleep(100 * time.Millisecond)
	}
	return nil, cfg, fmt.Errorf("daemon did not start; see %s", daemonLogPath())
}

func daemonAlive(c *client.Client) bool {
	ctx, cancel := context.WithTimeout(context.Background(), 700*time.Millisecond)
	defer cancel()
	return c.Alive(ctx)
}

func startDaemonBackground() error {
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	if err := os.MkdirAll(config.Dir(), 0o700); err != nil {
		return err
	}
	f, err := os.OpenFile(daemonLogPath(), os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o600)
	if err != nil {
		return err
	}
	cmd := exec.Command(exe, "daemon")
	cmd.Stdout = f
	cmd.Stderr = f
	cmd.Stdin = nil
	detachProcess(cmd)
	if err := cmd.Start(); err != nil {
		_ = f.Close()
		return err
	}
	_ = cmd.Process.Release()
	return f.Close()
}

func daemonLogPath() string {
	return filepath.Join(config.Dir(), "daemon.log")
}

// daemonLogMaxBytes caps the daemon log; one previous generation is kept as
// daemon.log.1 so a long-running daemon cannot grow without bound.
const daemonLogMaxBytes = 4 << 20

// openDaemonLog opens the daemon log for appending, rotating it first when it
// has grown past daemonLogMaxBytes. A nil result means "log to memory only".
func openDaemonLog() *os.File {
	if err := os.MkdirAll(config.Dir(), 0o700); err != nil {
		return nil
	}
	path := daemonLogPath()
	if st, err := os.Stat(path); err == nil && st.Size() > daemonLogMaxBytes {
		_ = os.Remove(path + ".1")
		_ = os.Rename(path, path+".1")
	}
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o600)
	if err != nil {
		return nil
	}
	return f
}

// ---------------------------------------------------------------------------
// Web and discovery
// ---------------------------------------------------------------------------

func runWeb(args []string) int {
	open := !hasFlag(args, "--no-open", "-n")
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	target := "http://" + c.Addr() + "/?token=" + url.QueryEscape(c.Token())
	if open {
		if err := openBrowser(target); err != nil {
			fmt.Fprintf(os.Stderr, "could not open a browser: %v\n", err)
			fmt.Println(target)
		}
	} else {
		fmt.Println(target)
	}
	return 0
}

func runDiscover(args []string) int {
	d, _, err := newDaemon()
	if err != nil {
		log.Error("load config", "err", err)
		return 1
	}
	defer d.Shutdown()
	timeout := 3 * time.Second
	if v := flagValue(args, "--timeout", "-t"); v != "" {
		if parsed, err := time.ParseDuration(v); err == nil {
			timeout = parsed
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), timeout+2*time.Second)
	defer cancel()
	devices, err := d.Discover(ctx, timeout)
	if err != nil {
		log.Error("discover", "err", err)
		return 1
	}
	if len(devices) == 0 {
		fmt.Println("no devices found")
	} else {
		fmt.Printf("%-24s %-24s %-8s %-12s %s\n", "NAME", "ADDRESS", "TRANSPORT", "VERSION", "PAIRING")
		for _, dev := range devices {
			pairing := ""
			if dev.Pairing {
				pairing = "required"
			}
			transport := dev.Transport
			if transport == "" {
				transport = "wifi"
			}
			fmt.Printf("%-24s %-24s %-8s %-12s %s\n", truncate(dev.Label(), 24), dev.Address, transport, dev.Version, pairing)
		}
	}
	if adb.Available() && !hasADBDevice(devices) && adb.USBADBInterfacePresent() {
		fmt.Fprintln(os.Stderr, "USB: an ADB interface is attached but adb lists no device; "+
			"check \"Allow USB debugging\" on the phone (or run: adb kill-server && adb start-server)")
	}
	if warning := daemon.WifiPowerSaveWarning(); warning != "" {
		fmt.Fprintln(os.Stderr, warning)
	}
	return 0
}

func hasADBDevice(devices []discovery.Device) bool {
	for _, dev := range devices {
		if dev.Transport == "adb" || strings.HasPrefix(dev.Address, "adb:") {
			return true
		}
	}
	return false
}

// ---------------------------------------------------------------------------
// Pairing and connection
// ---------------------------------------------------------------------------

func runPair(args []string) int {
	noConnect := hasFlag(args, "--no-connect")
	var positional []string
	for _, a := range args {
		if strings.HasPrefix(a, "-") {
			continue
		}
		positional = append(positional, a)
	}

	var target, code string
	switch {
	case len(positional) == 1 && strings.HasPrefix(positional[0], "sawtplus://"):
		var err error
		target, code, err = parsePairURI(positional[0])
		if err != nil {
			log.Error("pair", "err", err)
			return 2
		}
	case len(positional) >= 2:
		target, code = positional[0], positional[1]
	default:
		fmt.Fprintln(os.Stderr, "usage: sawt pair HOST:PORT CODE")
		fmt.Fprintln(os.Stderr, "   or: sawt pair 'sawtplus://pair?host=...&port=...&code=...'")
		return 2
	}

	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 40*time.Second)
	defer cancel()
	entry, err := c.Pair(ctx, target, code)
	if err != nil {
		log.Error("pair", "err", err)
		return 1
	}
	fmt.Printf("paired with %s (%s)\n", firstNonEmpty(entry.Name, entry.Address), entry.Address)
	if noConnect {
		return 0
	}

	if err := c.Connect(ctx, entry.Address); err != nil {
		log.Warn("paired, but could not start streaming", "err", err)
		return 0
	}
	st, err := waitStreaming(ctx, c, 15*time.Second)
	if err != nil {
		log.Warn("paired, but streaming did not start", "err", err)
		printStatus(st, false)
		return 0
	}
	fmt.Println("streaming started")
	printStatus(st, false)
	return 0
}

func parsePairURI(raw string) (string, string, error) {
	u, err := url.Parse(raw)
	if err != nil {
		return "", "", err
	}
	if u.Scheme != "sawtplus" || u.Host != "pair" {
		return "", "", fmt.Errorf("unsupported pairing URI %q", raw)
	}
	q := u.Query()
	host := q.Get("host")
	port := q.Get("port")
	code := q.Get("code")
	if host == "" || code == "" {
		return "", "", errors.New("pairing URI is missing host or code")
	}
	if port == "" {
		port = "8765"
	}
	return net.JoinHostPort(host, port), code, nil
}

func runConnect(args []string) int {
	target := ""
	for i := 0; i < len(args); i++ {
		a := args[i]
		// Skip the value of flags that take one, otherwise "connect
		// --timeout 20s" uses "20s" as the device address.
		if a == "--timeout" || a == "-t" {
			i++
			continue
		}
		if strings.HasPrefix(a, "-") {
			continue
		}
		target = a
		break
	}
	timeout := 15 * time.Second
	if v := flagValue(args, "--timeout", "-t"); v != "" {
		if parsed, err := time.ParseDuration(v); err == nil {
			timeout = parsed
		}
	}

	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	if warning := daemon.WifiPowerSaveWarning(); warning != "" {
		fmt.Fprintln(os.Stderr, warning)
	}
	ctx, cancel := context.WithTimeout(context.Background(), timeout+15*time.Second)
	defer cancel()
	if err := c.Connect(ctx, target); err != nil {
		log.Error("connect", "err", err)
		return 1
	}
	st, err := waitStreaming(ctx, c, timeout)
	if err != nil {
		if st.State == daemon.StatePairing {
			fmt.Fprintf(os.Stderr, "pairing required; run: sawt pair %s CODE\n", firstNonEmpty(st.Address, target))
			return 1
		}
		log.Error("connect", "err", err)
		printStatus(st, false)
		return 1
	}
	fmt.Println("streaming started")
	printStatus(st, false)
	return 0
}

func waitStreaming(ctx context.Context, c *client.Client, timeout time.Duration) (daemon.Status, error) {
	deadline := time.Now().Add(timeout)
	var last daemon.Status
	for {
		st, err := c.Status(ctx)
		if err == nil {
			last = st
			switch st.State {
			case daemon.StateStreaming:
				return st, nil
			case daemon.StatePairing:
				return st, errors.New("pairing required")
			}
		}
		if time.Now().After(deadline) {
			msg := fmt.Sprintf("timed out waiting for stream (state=%s)", firstNonEmpty(string(last.State), "unknown"))
			if last.Error != "" {
				msg += ": " + last.Error
			}
			return last, errors.New(msg)
		}
		select {
		case <-ctx.Done():
			return last, ctx.Err()
		case <-time.After(150 * time.Millisecond):
		}
	}
}

func runDisconnect(args []string) int {
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if err := c.Disconnect(ctx); err != nil {
		log.Error("disconnect", "err", err)
		return 1
	}
	fmt.Println("disconnected")
	return 0
}

func runUnpair(args []string) int {
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()

	var target string
	for _, a := range args {
		if !strings.HasPrefix(a, "-") {
			target = a
			break
		}
	}
	if target == "" {
		st, err := c.Status(ctx)
		if err != nil {
			log.Error("status", "err", err)
			return 1
		}
		target = st.Address
	}
	if strings.TrimSpace(target) == "" {
		fmt.Fprintln(os.Stderr, "usage: sawt unpair [TARGET]")
		return 2
	}
	if err := c.Unpair(ctx, target); err != nil {
		log.Error("unpair", "err", err)
		return 1
	}
	fmt.Printf("unpaired %s\n", target)
	return 0
}

// ---------------------------------------------------------------------------
// Status and controls
// ---------------------------------------------------------------------------

func runStatus(args []string) int {
	cfg, err := config.Load()
	if err != nil {
		log.Error("config", "err", err)
		return 1
	}
	token, err := config.LoadAPIToken()
	if err != nil {
		log.Error("config", "err", err)
		return 1
	}
	c := client.New(cfg.Daemon.WebAddr, token)
	asJSON := hasFlag(args, "--json", "-j")
	if !daemonAlive(c) {
		if !hasFlag(args, "--start") {
			// `status` is read-only: it never starts the daemon on its own.
			printStoppedStatus(cfg, asJSON)
			return 1
		}
		if c, _, err = ensureDaemonForce(true); err != nil {
			log.Error("daemon", "err", err)
			return 1
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	st, err := c.Status(ctx)
	if err != nil {
		log.Error("status", "err", err)
		return 1
	}
	printStatus(st, asJSON)
	return 0
}

func printStoppedStatus(cfg *config.Config, asJSON bool) {
	if asJSON {
		fmt.Println(`{"state":"stopped","daemon":false}`)
		return
	}
	fmt.Printf("%-11s %s\n", "state:", "stopped")
	fmt.Printf("%-11s %s\n", "daemon:", "not running")
	fmt.Printf("%-11s %s\n", "web:", cfg.Daemon.WebAddr)
	fmt.Printf("%-11s %s\n", "hint:", "sawt daemon   (or: sawt status --start)")
}

func printStatus(st daemon.Status, asJSON bool) {
	if asJSON {
		data, _ := json.MarshalIndent(st, "", "  ")
		fmt.Println(string(data))
		return
	}
	device := firstNonEmpty(st.Device, "-")
	mute := "off"
	if st.Mute {
		mute = "on"
	}
	fmt.Printf("%-11s %s\n", "state:", st.State)
	fmt.Printf("%-11s %s\n", "device:", device)
	fmt.Printf("%-11s %s\n", "address:", firstNonEmpty(st.Address, "-"))
	fmt.Printf("%-11s %s\n", "transport:", firstNonEmpty(st.Transport, "-"))
	fmt.Printf("%-11s %s\n", "source:", firstNonEmpty(st.Source, "-"))
	fmt.Printf("%-11s %d Hz, %d ch, %d ms\n", "audio:", st.Rate, st.Channels, st.FrameMS)
	fmt.Printf("%-11s %d connected, %d frames, %d dropped, rtt %d ms\n", "traffic:", st.Clients, st.Frames, st.Dropped, st.RTTMS)
	fmt.Printf("%-11s %s\n", "queue:", formatQueueStatus(st))
	fmt.Printf("%-11s gain %.2fx, mute %s\n", "input:", st.Gain, mute)
	if st.Error != "" {
		fmt.Printf("%-11s %s\n", "error:", st.Error)
	}
}

func formatQueueStatus(st daemon.Status) string {
	age := func(ms *int64) string {
		if ms == nil {
			return "-"
		}
		return fmt.Sprintf("%dms", *ms)
	}
	return fmt.Sprintf("depth %d/%d, max %d, dropped %d, oldest %s, newest %s",
		st.QueueDepth, st.QueueCapacity, st.QueueMaxDepth, st.QueueDropped,
		age(st.QueueOldestAgeMS), age(st.QueueNewestAgeMS))
}

func runLogs(args []string) int {
	limit := 20
	if v := flagValue(args, "-n", "--lines"); v != "" {
		if n, err := strconv.Atoi(v); err == nil && n > 0 {
			limit = n
		}
	}
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	logs, err := c.Logs(ctx)
	if err != nil {
		log.Error("logs", "err", err)
		return 1
	}
	if hasFlag(args, "--json", "-j") {
		data, _ := json.MarshalIndent(logs, "", "  ")
		fmt.Println(string(data))
		return 0
	}
	if len(logs) > limit {
		logs = logs[len(logs)-limit:]
	}
	for _, entry := range logs {
		fmt.Printf("%s %-5s %s\n", entry.Time.Format("15:04:05"), strings.ToUpper(entry.Level), entry.Message)
	}
	return 0
}

func runGain(args []string) int {
	if len(args) < 1 {
		fmt.Fprintln(os.Stderr, "usage: sawt gain 1.5x")
		return 2
	}
	gain, err := config.ParseGain(args[0])
	if err != nil {
		log.Error("gain", "err", err)
		return 2
	}
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if err := c.Gain(ctx, gain); err != nil {
		log.Error("gain", "err", err)
		return 1
	}
	fmt.Printf("gain set to %.2fx\n", gain)
	return 0
}

func runMute(args []string) int {
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()

	mute := false
	switch strings.ToLower(firstNonEmpty(args...)) {
	case "", "toggle":
		st, err := c.Status(ctx)
		if err != nil {
			log.Error("status", "err", err)
			return 1
		}
		mute = !st.Mute
	case "on", "true", "1", "mute":
		mute = true
	case "off", "false", "0", "unmute":
		mute = false
	default:
		fmt.Fprintln(os.Stderr, "usage: sawt mute [on|off|toggle]")
		return 2
	}
	if err := c.Mute(ctx, mute); err != nil {
		log.Error("mute", "err", err)
		return 1
	}
	if mute {
		fmt.Println("muted")
	} else {
		fmt.Println("unmuted")
	}
	return 0
}

// ---------------------------------------------------------------------------
// Host audio devices and diagnostics
// ---------------------------------------------------------------------------

// runAudio lists the host audio endpoints and chooses the one Sawt+ writes to.
// On Windows that is a virtual cable's playback side ("CABLE Input"); apps then
// record from the matching "CABLE Output". On Unix the daemon creates its own
// PipeWire/PulseAudio source, so the list is informational.
func runAudio(args []string) int {
	cfg, err := config.Load()
	if err != nil {
		log.Error("config", "err", err)
		return 1
	}
	sub := "list"
	if len(args) > 0 {
		sub = strings.ToLower(args[0])
	}
	switch sub {
	case "list", "ls":
		return listAudioDevices(cfg, hasFlag(args, "--json", "-j"))
	case "device", "set":
		if len(args) < 2 {
			fmt.Fprintln(os.Stderr, `usage: sawt audio device "CABLE Input"`)
			return 2
		}
		return setAudioDevice(cfg, strings.Join(args[1:], " "))
	case "test", "selftest":
		return runAudioTest(cfg, args)
	default:
		fmt.Fprintf(os.Stderr, "unknown audio subcommand %q\n\n", sub)
		fmt.Fprintln(os.Stderr, "usage: sawt audio [list | device NAME]")
		return 2
	}
}

func listAudioDevices(cfg *config.Config, asJSON bool) int {
	devices, err := audio.ListDevices()
	if err != nil {
		log.Error("audio", "err", err)
		return 1
	}
	// On Windows the match string selects a render endpoint; on Unix the
	// configured source name is what matters.
	pattern := cfg.Audio.DeviceMatch
	if runtime.GOOS != "windows" {
		pattern = cfg.Audio.SourceName
	}
	matched, haveMatch := audio.MatchDevice(devices, pattern)

	if asJSON {
		data, _ := json.MarshalIndent(struct {
			DeviceMatch string         `json:"device_match"`
			Source      string         `json:"source"`
			Matched     string         `json:"matched,omitempty"`
			Devices     []audio.Device `json:"devices"`
		}{
			DeviceMatch: cfg.Audio.DeviceMatch,
			Source:      cfg.Audio.SourceName,
			Matched:     matched.DisplayName(),
			Devices:     devices,
		}, "", "  ")
		fmt.Println(string(data))
		return 0
	}

	if runtime.GOOS == "windows" {
		fmt.Printf("%-11s %s\n", "match:", pattern)
	} else {
		fmt.Printf("%-11s %s %s\n", "source:", cfg.Audio.SourceName, "(created on demand)")
	}
	if len(devices) == 0 {
		fmt.Println("  no audio devices found")
		return 0
	}
	for _, d := range devices {
		marker := " "
		if haveMatch && d.ID == matched.ID {
			marker = "*"
		}
		fmt.Printf("  %s %-46s %s\n", marker, d.DisplayName(), d.State)
	}
	return 0
}

// setAudioDevice stores the Windows endpoint match. When the daemon is
// running the change goes through /api/config so the daemon does not
// overwrite it later with its in-memory copy.
func setAudioDevice(cfg *config.Config, name string) int {
	name = strings.TrimSpace(name)
	if name == "" {
		fmt.Fprintln(os.Stderr, `usage: sawt audio device "CABLE Input"`)
		return 2
	}

	saved := false
	if token, err := config.LoadAPIToken(); err == nil {
		c := client.New(cfg.Daemon.WebAddr, token)
		if daemonAlive(c) {
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			if cur, err := c.Config(ctx); err == nil {
				cur.Audio.DeviceMatch = name
				// An older daemon drops fields it does not know; only trust the
				// round-trip when the value comes back.
				if updated, err := c.SetConfig(ctx, *cur); err == nil && updated.Audio.DeviceMatch == name {
					saved = true
				}
			}
		}
	}
	if !saved {
		cfg.Audio.DeviceMatch = name
		if err := cfg.Save(); err != nil {
			log.Error("config", "err", err)
			return 1
		}
	}

	fmt.Printf("device match: %s\n", name)
	if runtime.GOOS == "windows" {
		fmt.Println("Reconnect (or restart the daemon) to use the new playback endpoint.")
	} else {
		fmt.Println("device_match is only used on Windows; Linux creates its own PipeWire/PulseAudio source.")
	}
	return 0
}

// runAudioTest writes a short sine tone through the configured endpoint. It
// exercises the whole audio path without a phone and refuses to run while the
// daemon is up, so it cannot disturb a live stream.
func runAudioTest(cfg *config.Config, args []string) int {
	if token, err := config.LoadAPIToken(); err == nil {
		c := client.New(cfg.Daemon.WebAddr, token)
		if daemonAlive(c) {
			fmt.Fprintln(os.Stderr, "the daemon is running; stop it first (sawt shutdown) so the test does not disturb a live stream")
			return 1
		}
	}

	seconds := 3
	if v := flagValue(args, "-d", "--seconds"); v != "" {
		if n, err := strconv.Atoi(v); err == nil && n > 0 && n <= 30 {
			seconds = n
		}
	}

	ctx, cancel := signalContext()
	defer cancel()

	src, err := audio.NewSource(cfg.Audio)
	if err != nil {
		log.Error("audio", "err", err)
		return 1
	}
	defer src.Close()
	if err := src.Start(ctx); err != nil {
		log.Error("audio", "err", err)
		return 1
	}

	rate, channels, frameMS := cfg.Audio.Rate, cfg.Audio.Channels, cfg.Audio.FrameMS
	if rate <= 0 {
		rate = 48000
	}
	if channels <= 0 {
		channels = 1
	}
	if frameMS <= 0 {
		frameMS = 20
	}
	frame := make([]byte, rate*frameMS/1000*channels*2)
	interval := time.Duration(frameMS) * time.Millisecond
	frames := seconds * 1000 / frameMS

	fmt.Printf("writing %d s of 440 Hz to %s\n", seconds, src.Name())
	fmt.Println("select this device as the microphone in a recording app to verify it")
	start := time.Now()
	var phase float64
	for i := 0; i < frames; i++ {
		audio.Tone(frame, rate, channels, 440, &phase)
		src.Write(frame)
		if d := time.Until(start.Add(time.Duration(i+1) * interval)); d > 0 {
			time.Sleep(d)
		}
	}
	time.Sleep(200 * time.Millisecond) // let the engine drain

	written, dropped, _ := src.Stats()
	fmt.Printf("wrote %d bytes, %d frames dropped\n", written, dropped)
	return 0
}

// doctorCheck is one line of `sawt doctor` output.
type doctorCheck struct {
	Name   string `json:"name"`
	Status string `json:"status"` // ok, warn, fail
	Detail string `json:"detail"`
}

// runDoctor inspects the host without changing anything. It never starts the
// daemon and never touches the phone.
func runDoctor(args []string) int {
	asJSON := hasFlag(args, "--json", "-j")
	cfg, cfgErr := config.Load()
	if cfgErr != nil {
		cfg = config.Default()
	}

	var checks []doctorCheck
	failed := false
	add := func(name, status, detail string) {
		checks = append(checks, doctorCheck{Name: name, Status: status, Detail: detail})
		if status == "fail" {
			failed = true
		}
	}

	if cfgErr != nil {
		add("config", "fail", cfgErr.Error())
	} else if err := os.MkdirAll(config.Dir(), 0o700); err != nil {
		add("config", "fail", err.Error())
	} else {
		add("config", "ok", config.Dir())
	}

	devices, devErr := audio.ListDevices()
	if runtime.GOOS == "windows" {
		switch {
		case devErr != nil:
			add("audio", "fail", devErr.Error())
		default:
			dev, ok := audio.MatchDevice(devices, cfg.Audio.DeviceMatch)
			switch {
			case !ok:
				add("audio", "fail", audio.MissingDeviceError(cfg.Audio.DeviceMatch, devices).Error())
			case !dev.Active:
				add("audio", "fail", fmt.Sprintf("%s is %s; enable it in the Windows sound settings", dev.DisplayName(), dev.State))
			default:
				add("audio", "ok", dev.DisplayName()+" · "+dev.State)
			}
		}
	} else {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		err := audio.Available(ctx)
		cancel()
		if err != nil {
			add("audio", "warn", "PulseAudio/PipeWire not reachable; the daemon creates "+cfg.Audio.SourceName+" when it starts")
		} else {
			add("audio", "ok", "PipeWire/PulseAudio ready; source "+cfg.Audio.SourceName)
		}
	}

	daemonRunning := false
	if token, err := config.LoadAPIToken(); err == nil {
		c := client.New(cfg.Daemon.WebAddr, token)
		daemonRunning = daemonAlive(c)
	}
	if daemonRunning {
		add("daemon", "ok", "running on "+cfg.Daemon.WebAddr)
	} else {
		add("daemon", "warn", "not running (sawt daemon, or: sawt status --start)")
	}

	if path, err := exec.LookPath("adb"); err == nil {
		add("adb", "ok", path)
	} else {
		add("adb", "warn", "not found; USB/ADB needs Android platform-tools (Wi-Fi still works)")
	}

	sessionType := os.Getenv("XDG_SESSION_TYPE")
	desktop := os.Getenv("XDG_CURRENT_DESKTOP")
	if sessionType == "" {
		sessionType = "unknown"
	}
	sessionDetail := sessionType
	if desktop != "" {
		sessionDetail += " · " + desktop
	}
	if os.Getenv("DISPLAY") != "" || os.Getenv("WAYLAND_DISPLAY") != "" {
		add("session", "ok", sessionDetail)
	} else {
		add("session", "warn", sessionDetail+" · no DISPLAY/WAYLAND_DISPLAY; `sawt web` will print the URL instead of opening a browser")
	}

	if bin, ok := firstBrowser(); ok {
		add("browser", "ok", bin)
	} else {
		add("browser", "warn", "no browser opener found; install xdg-utils or set $BROWSER (sawt web prints the URL)")
	}

	if st, err := autostart.Status(); err != nil {
		add("autostart", "warn", err.Error())
	} else if st.Enabled {
		status := "ok"
		detail := string(st.Layer) + " · " + st.Path
		if st.Detected != autostart.LayerNone && st.Layer != st.Detected {
			status = "warn"
			detail += " · detected " + string(st.Detected) + "; run `sawt autostart on` to switch"
		}
		if !st.UpToDate {
			status = "warn"
			detail += " · outdated; run `sawt autostart on`"
		}
		for _, l := range st.Layers {
			if l.Enabled && l.Layer != st.Layer {
				status = "warn"
				detail += " · duplicate " + string(l.Layer)
			}
		}
		add("autostart", status, detail)
	} else {
		detail := "disabled"
		if st.Detected != autostart.LayerNone {
			detail += " · detected " + string(st.Detected)
		}
		if st.Manual != "" {
			detail += " · manual: " + st.Manual
		}
		add("autostart", "warn", detail)
	}

	if _, err := exec.LookPath("systemctl"); err == nil {
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		err := exec.CommandContext(ctx, "systemctl", "--user", "show-environment").Run()
		cancel()
		if err != nil {
			add("systemd", "warn", "user manager not reachable; systemd autostart will not work")
		} else {
			add("systemd", "ok", "user manager reachable")
		}
	}

	if dir := config.RuntimeDir(); dir != "" {
		if err := os.MkdirAll(dir, 0o700); err != nil {
			add("runtime", "fail", err.Error())
		} else {
			add("runtime", "ok", dir)
		}
	}

	if asJSON {
		data, _ := json.MarshalIndent(struct {
			Version string        `json:"version"`
			OS      string        `json:"os"`
			Arch    string        `json:"arch"`
			OK      bool          `json:"ok"`
			Checks  []doctorCheck `json:"checks"`
		}{
			Version: version.Version,
			OS:      runtime.GOOS,
			Arch:    runtime.GOARCH,
			OK:      !failed,
			Checks:  checks,
		}, "", "  ")
		fmt.Println(string(data))
		if failed {
			return 1
		}
		return 0
	}

	fmt.Printf("%s %s (%s/%s)\n\n", version.App, version.Version, runtime.GOOS, runtime.GOARCH)
	for _, c := range checks {
		fmt.Printf("  [%-4s] %-7s %s\n", c.Status, c.Name, c.Detail)
	}
	fmt.Println()
	if failed {
		fmt.Println("some checks failed")
		return 1
	}
	fmt.Println("no blocking problems")
	return 0
}

// runAutoTransport reads or sets Daemon.AutoTransport: which transport the
// daemon prefers when it auto-connects on start.
func runAutoTransport(args []string) int {
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	cfg, err := c.Config(ctx)
	if err != nil {
		log.Error("config", "err", err)
		return 1
	}
	if len(args) < 1 {
		fmt.Println(cfg.Daemon.AutoTransport)
		return 0
	}
	mode := strings.ToLower(args[0])
	switch mode {
	case config.AutoTransportAuto, config.AutoTransportUSB, config.AutoTransportWiFi:
	default:
		fmt.Fprintln(os.Stderr, "usage: sawt autotransport [auto|usb|wifi]")
		return 2
	}
	cfg.Daemon.AutoTransport = mode
	if _, err := c.SetConfig(ctx, *cfg); err != nil {
		log.Error("autotransport", "err", err)
		return 1
	}
	fmt.Printf("auto transport set to %s\n", mode)
	return 0
}

// runAutostart controls the per-user autostart layer for the daemon. It works
// without a running daemon, so it can always recover a broken setup.
func runAutostart(args []string) int {
	action := strings.ToLower(firstNonEmpty(args...))
	if action == "" {
		action = "status"
	}
	switch action {
	case "status":
		st, err := autostart.Status()
		if err != nil {
			log.Error("autostart", "err", err)
			return 1
		}
		if st.Enabled {
			fmt.Printf("enabled (%s)\n", st.Layer)
		} else {
			fmt.Println("disabled")
		}
		fmt.Printf("detected: %s", st.Detected)
		if st.Reason != "" {
			fmt.Printf(" — %s", st.Reason)
		}
		fmt.Println()
		if st.Path != "" {
			fmt.Printf("path: %s\n", st.Path)
		}
		if st.Enabled && !st.UpToDate {
			fmt.Println("note: the entry points at an older binary; run `sawt autostart on` to refresh it")
		}
		if st.Enabled && st.Detected != autostart.LayerNone && st.Layer != st.Detected {
			fmt.Printf("note: detected %s but %s is enabled; run `sawt autostart on` to switch\n", st.Detected, st.Layer)
		}
		for _, l := range st.Layers {
			if l.Enabled && l.Layer != st.Layer {
				fmt.Printf("warning: %s is also enabled (%s); run `sawt autostart off` then `on`\n", l.Layer, l.Path)
			}
		}
		if !st.Enabled && st.Manual != "" {
			fmt.Printf("manual: add this line to your window manager startup:\n  %s\n", st.Manual)
		}
		return 0
	case "on", "enable":
		st, err := autostart.Enable()
		if err != nil {
			log.Error("autostart", "err", err)
			return 1
		}
		if st.Enabled {
			fmt.Printf("autostart enabled (%s): %s\n", st.Layer, st.Path)
			return 0
		}
		fmt.Printf("no supported autostart mechanism detected: %s\n", st.Reason)
		if st.Manual != "" {
			fmt.Printf("add this line to your window manager startup:\n  %s\n", st.Manual)
		}
		return 0
	case "off", "disable":
		if err := autostart.Disable(); err != nil {
			log.Error("autostart", "err", err)
			return 1
		}
		fmt.Println("autostart disabled")
		return 0
	default:
		fmt.Fprintln(os.Stderr, "usage: sawt autostart [on|off|status]")
		return 2
	}
}

// runAutoLaunch reads or sets Daemon.LaunchApp: whether an ADB connection may
// start the phone app when it is not running. It has no effect on Wi-Fi.
func runAutoLaunch(args []string) int {
	c, _, err := ensureDaemon()
	if err != nil {
		log.Error("daemon", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	cfg, err := c.Config(ctx)
	if err != nil {
		log.Error("config", "err", err)
		return 1
	}
	if len(args) == 0 {
		if cfg.Daemon.LaunchApp {
			fmt.Println("on")
		} else {
			fmt.Println("off")
		}
		return 0
	}
	var next bool
	switch strings.ToLower(args[0]) {
	case "on", "true", "1":
		next = true
	case "off", "false", "0":
		next = false
	default:
		fmt.Fprintln(os.Stderr, "usage: sawt autolaunch [on|off]")
		return 2
	}
	cfg.Daemon.LaunchApp = next
	if _, err := c.SetConfig(ctx, *cfg); err != nil {
		log.Error("autolaunch", "err", err)
		return 1
	}
	if next {
		fmt.Println("USB auto-launch enabled")
	} else {
		fmt.Println("USB auto-launch disabled")
	}
	return 0
}

// ---------------------------------------------------------------------------
// ADB, build, install
// ---------------------------------------------------------------------------

func runADB(args []string) int {
	if len(args) == 0 {
		fmt.Fprintln(os.Stderr, "usage: sawt adb [devices|pair|connect|disconnect|run|install]")
		return 2
	}
	if !adb.Available() {
		log.Error("adb not found; install android-tools")
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()

	switch args[0] {
	case "devices", "ls":
		devices, restarted, err := adb.DevicesFresh(ctx)
		if err != nil {
			log.Error("adb devices", "err", err)
			return 1
		}
		if restarted {
			fmt.Fprintln(os.Stderr, "adb server was stale; restarted it")
		}
		for _, d := range devices {
			fmt.Printf("%-24s %-12s %s\n", d.Serial, d.State, d.Model)
		}
		if len(devices) == 0 && adb.USBADBInterfacePresent() {
			fmt.Fprintln(os.Stderr, "USB: an ADB interface is attached but adb lists no device; "+
				"check \"Allow USB debugging\" on the phone")
		}
		return 0
	case "pair":
		if len(args) < 3 {
			fmt.Fprintln(os.Stderr, "usage: sawt adb pair HOST:PORT CODE")
			return 2
		}
		m := adb.New("")
		if err := m.Pair(ctx, args[1], args[2]); err != nil {
			log.Error("adb pair", "err", err)
			return 1
		}
		fmt.Println("paired successfully")
		return 0
	case "connect":
		if len(args) < 2 {
			fmt.Fprintln(os.Stderr, "usage: sawt adb connect HOST:PORT")
			return 2
		}
		m := adb.New("")
		if err := m.Connect(ctx, args[1]); err != nil {
			log.Error("adb connect", "err", err)
			return 1
		}
		fmt.Println("connected")
		return 0
	case "disconnect":
		m := adb.New("")
		addr := ""
		if len(args) > 1 {
			addr = args[1]
		}
		if err := m.Disconnect(ctx, addr); err != nil {
			log.Error("adb disconnect", "err", err)
			return 1
		}
		return 0
	case "run":
		serial := serialFlag(args[1:])
		c, _, err := ensureDaemon()
		if err != nil {
			log.Error("daemon", "err", err)
			return 1
		}
		if err := c.Connect(ctx, "adb:"+serial); err != nil {
			log.Error("adb run", "err", err)
			return 1
		}
		st, err := waitStreaming(ctx, c, 60*time.Second)
		if err != nil {
			log.Error("adb run", "err", err)
			printStatus(st, false)
			return 1
		}
		fmt.Println("streaming started over ADB")
		printStatus(st, false)
		return 0
	case "install":
		if len(args) < 2 {
			fmt.Fprintln(os.Stderr, "usage: sawt adb install path/to/app.apk")
			return 2
		}
		if err := adb.Install(ctx, args[1], serialFlag(args[2:])); err != nil {
			log.Error("adb install", "err", err)
			return 1
		}
		fmt.Println("installed")
		return 0
	default:
		fmt.Fprintf(os.Stderr, "unknown adb command %q\n", args[0])
		return 2
	}
}

func runBuild(args []string) int {
	task := ":app:assembleDebug"
	if os.Getenv("SAWT_PROFILE") == "release" {
		task = ":app:assembleRelease"
	}
	return runGradle(task)
}

func runInstall(args []string) int {
	apk := "app/build/outputs/apk/debug/app-debug.apk"
	if os.Getenv("SAWT_PROFILE") == "release" {
		apk = "app/build/outputs/apk/release/app-release.apk"
	}
	if len(args) > 0 {
		apk = args[0]
	}
	abs, err := filepath.Abs(apk)
	if err != nil {
		log.Error("resolve apk", "err", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
	defer cancel()
	if err := adb.Install(ctx, abs, ""); err != nil {
		log.Error("install", "err", err)
		return 1
	}
	return 0
}

func runGradle(task string) int {
	gradlew := "./gradlew"
	if _, err := os.Stat(gradlew); err != nil {
		log.Error("gradlew not found; run from the project root")
		return 1
	}
	cmd := exec.Command(gradlew, task)
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	cmd.Stdin = os.Stdin
	if err := cmd.Run(); err != nil {
		log.Error("gradle", "task", task, "err", err)
		return 1
	}
	return 0
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

func printHelp() {
	fmt.Print(`Sawt+ - use an Android device as a wireless microphone

Usage:
  sawt [command]

Commands:
  daemon              Run the headless daemon and local web API in this terminal
  shutdown            Stop a daemon running in the background
  web [--no-open]     Open the browser interface (starts the daemon if needed)
  status [--json] [--start]  Show state; --start launches the daemon
  logs [-n N]         Show recent daemon log lines
  discover            Scan for Wi-Fi and USB/ADB devices
  pair TARGET CODE    Pair by host:port and code (also accepts a sawtplus:// URI)
  pair --no-connect   Pair only, do not start streaming
  unpair [TARGET]     Forget a saved pairing (default: current device)
  connect [TARGET]    Connect and stream (target: host:port, name, or adb:SERIAL)
  disconnect, stop    Stop streaming
  gain 1.5x           Set input level (0..8, or 0%..800%)
  mute [on|off]       Mute or unmute the microphone (default: toggle)
  audio [list]        List host audio devices (Windows: VB-CABLE "CABLE Input")
  audio device NAME   Choose the Windows playback endpoint to write into
  audio test [-d N]   Play a short tone to verify the audio path (daemon stopped)
  doctor [--json]     Check the host: audio, daemon, adb, browser, session, autostart
  autotransport MODE  Auto-connect preference: auto, usb, or wifi
  autostart [on|off]  Start the daemon with the desktop session (XDG autostart)
  autolaunch [on|off] Launch the phone app over USB when it is not running
  adb <cmd>           USB/ADB: devices, pair, connect, disconnect, run, install
  desktop [action]    Linux shortcuts: install, remove, status [--desktop]
  version             Print the version
  help                Show this help

Most commands start the headless daemon automatically if it is not running;
status stays read-only unless you pass --start.
The daemon log is at ~/.config/sawt-plus/daemon.log.

Environment:
  SAWT_NO_AUTOSTART         set to 1 to require an explicit daemon
  ANDROID_SERIAL            ADB serial for the USB/ADB transport
`)
}

func hasFlag(args []string, names ...string) bool {
	for _, a := range args {
		for _, name := range names {
			if a == name {
				return true
			}
		}
	}
	return false
}

func flagValue(args []string, names ...string) string {
	for i, a := range args {
		for _, name := range names {
			if a == name && i+1 < len(args) {
				return args[i+1]
			}
			if strings.HasPrefix(a, name+"=") {
				return strings.TrimPrefix(a, name+"=")
			}
		}
	}
	return ""
}

func serialFlag(args []string) string {
	for i, a := range args {
		if (a == "-s" || a == "--serial") && i+1 < len(args) {
			return args[i+1]
		}
	}
	return os.Getenv("ANDROID_SERIAL")
}

func signalContext() (context.Context, context.CancelFunc) {
	ctx, cancel := context.WithCancel(context.Background())
	ch := make(chan os.Signal, 1)
	signal.Notify(ch, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-ch
		cancel()
	}()
	return ctx, cancel
}

func truncate(s string, n int) string {
	s = strings.TrimSpace(s)
	if len(s) <= n {
		return s
	}
	if n <= 1 {
		return s[:n]
	}
	return s[:n-1] + "…"
}

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}
