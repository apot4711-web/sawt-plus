package com.sawtplus.app;

import android.Manifest;
import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ArgbEvaluator;
import android.animation.ValueAnimator;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.content.res.Resources;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.TextUtils;
import android.view.HapticFeedbackConstants;
import android.view.LayoutInflater;
import android.view.View;
import android.view.animation.DecelerateInterpolator;
import android.view.animation.LinearInterpolator;
import android.widget.EditText;
import android.widget.TextView;

import androidx.appcompat.app.AppCompatActivity;
import androidx.appcompat.app.AppCompatDelegate;
import androidx.appcompat.content.res.AppCompatResources;
import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;

import com.google.android.material.bottomsheet.BottomSheetDialog;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.DynamicColors;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.materialswitch.MaterialSwitch;
import com.google.android.material.slider.Slider;
import com.google.android.material.snackbar.Snackbar;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

public class MainActivity extends AppCompatActivity {
    private static final int REQUEST_PERMISSIONS = 100;

    private final Handler handler = new Handler(Looper.getMainLooper());

    private TextView statusView;
    private TextView addressView;
    private View pairingSection;
    private TextView codeView;
    private TextView pairingExpiryView;
    private TextView pairingUnavailableView;
    /** Theme row inside the open settings sheet, refreshed on selection. */
    private TextView themeValueView;
    /** Diagnostics views inside the settings sheet; null while it is closed. */
    private TextView sourceView;
    private TextView certFingerprintValueView;
    private TextView errorView;
    private MaterialButton startButton;
    private PowerIconDrawable startIcon;
    private MaterialButton newCodeButton;
    private MaterialButton muteButton;
    private TextView muteLabelView;
    private MaterialSwitch wifiSwitch;
    private Slider gainSlider;
    private TextView gainValueView;
    private TokenStore tokens;
    private boolean muteUiReady;
    private boolean renderedMuted;
    private boolean targetMuted;
    private ValueAnimator muteAnimator;
    private boolean muteAnimatorSwapped;
    private boolean startUiReady;
    private boolean renderedRunning;
    private boolean resumed;
    private ValueAnimator startColorAnimator;
    private ValueAnimator startIconAnimator;
    private boolean startLabelSwapped;
    private int startCurrentBgColor;
    private int startCurrentFgColor;
    private int startCurrentStrokeColor;
    private float startCurrentStrokeWidth;
    private float startCurrentIconRotation;
    private float startCurrentIconScale = 1f;

    private boolean syncingUi;
    private String uiError = "";
    /**
     * Set right before a language/theme change recreates the activity, so the
     * settings sheet is shown again with the new value. Without this the sheet
     * vanishes on the recreate and the user has to open it again to see that
     * anything changed.
     */
    private static boolean reopenSettingsAfterChange;
    /** Set while a theme change is waiting for its fallback recreate. */
    private boolean themeRecreatePosted;

    /** How often the screen re-reads ServiceState while it is visible. */
    private static final long POLL_INTERVAL_MS = 500;
    /** Smooth colour sweep when the service starts or stops. */
    private static final long START_COLOR_MS = 240;
    /** One-shot power-icon snap on state change; never loops. */
    private static final long START_ICON_MS = 280;
    /** Degrees the power icon rotates in from before snapping upright. */
    private static final float START_ICON_ANGLE = 70f;
    /** Starting scale of the power-icon snap. */
    private static final float START_ICON_MIN_SCALE = 0.82f;
    /** Point in the colour sweep where the label switches state. */
    private static final float START_TEXT_SWAP_AT = 0.35f;
    /** Short fade/scale swap when the mute icon changes. */
    private static final long MUTE_SWAP_MS = 180;
    /**
     * The slider shows 0..100% on its first half (0..1 gain) and
     * 100%..800% on its second half (1..8 gain), so the normal 100% level
     * sits at the centre of the track in both LTR and RTL layouts.
     */
    private static final float GAIN_MAX = 8f;
    private static final float SLIDER_MID = 2f;
    private static final float SLIDER_MAX = 4f;
    private static final float SLIDER_STEP = 0.05f;
    /**
     * Minimum gap between two writes of the frame-counter line. uiautomator's
     * dump waits for one full second without accessibility events, and every
     * setText emits one; a 500 ms counter therefore made `uiautomator dump`
     * fail with "could not get idle state". With the 500 ms poller this
     * yields a ~1.5 s cadence, which leaves more than that quiet second.
     */
    private static final long STATS_INTERVAL_MS = 1500;
    /** Time of the last frame-counter write, in uptime milliseconds. */
    private long lastStatsAt;
    /** Last frame-counter text that was actually rendered. */
    private String lastStatsText = "";

    private final Runnable poller = new Runnable() {
        @Override
        public void run() {
            updateUi();
            handler.postDelayed(this, POLL_INTERVAL_MS);
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        tokens = new TokenStore(this);
        super.onCreate(savedInstanceState);
        if (tokens.dynamicColors()) {
            DynamicColors.applyToActivityIfAvailable(this);
        }
        tokens.deviceId();
        // Stop must survive a process restart: without this, reopening the app
        // (or the PC daemon bringing it to the front) started the microphone
        // again after the user had explicitly stopped it.
        ServiceState.userStopped = tokens.userStopped();
        setContentView(R.layout.activity_main);
        bindViews();
        applyInsets();
        applySystemBarAppearance();
        setupToolbar();
        setupListeners();
        ServiceState.muted = tokens.muted();

        if (missingPermissions().isEmpty()) {
            if (!ServiceState.userStopped) {
                RecordService.start(this);
            }
        } else {
            ActivityCompat.requestPermissions(this,
                    missingPermissions().toArray(new String[0]), REQUEST_PERMISSIONS);
        }
        updateUi();
        if (reopenSettingsAfterChange) {
            reopenSettingsAfterChange = false;
            handler.post(this::showSettingsSheet);
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        // launchMode=singleTop: the PC daemon (or a notification) may bring us
        // back with another MAIN intent. Refresh in place instead of stacking
        // a new activity and restarting the whole screen.
        updateUi();
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
        // Refresh from ServiceState before (re)starting animations so a state
        // change that happened while paused is reflected immediately.
        updateUi();
        handler.post(poller);
    }

    @Override
    protected void onPause() {
        super.onPause();
        resumed = false;
        stopStartAnimations();
        stopMuteAnimation();
        handler.removeCallbacks(poller);
    }

    @Override
    protected void onDestroy() {
        resumed = false;
        stopStartAnimations();
        stopMuteAnimation();
        super.onDestroy();
    }

    /** Keeps the in-memory flag and the persisted one in sync. */
    private void setUserStopped(boolean stopped) {
        ServiceState.userStopped = stopped;
        if (tokens != null) {
            tokens.setUserStopped(stopped);
        }
    }

    // ------------------------------------------------------------------
    // Permissions
    // ------------------------------------------------------------------

    private List<String> missingPermissions() {
        List<String> missing = new ArrayList<>();
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO)
                != PackageManager.PERMISSION_GRANTED) {
            missing.add(Manifest.permission.RECORD_AUDIO);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED) {
            missing.add(Manifest.permission.POST_NOTIFICATIONS);
        }
        return missing;
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode != REQUEST_PERMISSIONS) {
            return;
        }
        if (missingPermissions().isEmpty()) {
            uiError = "";
            setUserStopped(false);
            RecordService.start(this);
        } else {
            showError(getString(R.string.permission_microphone_required));
        }
        updateUi();
    }

    // ------------------------------------------------------------------
    // UI setup
    // ------------------------------------------------------------------

    private void bindViews() {
        statusView = findViewById(R.id.statusView);
        addressView = findViewById(R.id.addressView);
        pairingSection = findViewById(R.id.pairingSection);
        codeView = findViewById(R.id.codeView);
        pairingExpiryView = findViewById(R.id.pairingExpiryView);
        pairingUnavailableView = findViewById(R.id.pairingUnavailableView);
        errorView = findViewById(R.id.errorView);
        startButton = findViewById(R.id.startButton);
        Drawable power = AppCompatResources.getDrawable(this, R.drawable.ic_power);
        if (power != null) {
            startIcon = new PowerIconDrawable(power);
            startButton.setIcon(startIcon);
        }
        newCodeButton = findViewById(R.id.newCodeButton);
        wifiSwitch = findViewById(R.id.wifiSwitch);
        muteButton = findViewById(R.id.muteButton);
        muteLabelView = findViewById(R.id.muteLabelView);
        gainSlider = findViewById(R.id.gainSlider);
        gainValueView = findViewById(R.id.gainValueView);
        // Streaming always uses ASCII digits, even in Arabic locales.
        codeView.setTextLocale(Locale.US);
    }

    private void applySystemBarAppearance() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            return;
        }
        boolean dark = (getResources().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        WindowInsetsControllerCompat controller =
                WindowCompat.getInsetsController(getWindow(), getWindow().getDecorView());
        controller.setAppearanceLightStatusBars(!dark);
        controller.setAppearanceLightNavigationBars(!dark);
    }

    private void applyInsets() {
        View root = findViewById(R.id.root);
        View content = findViewById(R.id.content);
        ViewCompat.setOnApplyWindowInsetsListener(root, (view, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars());
            if (content.getPaddingTop() != bars.top
                    || content.getPaddingBottom() != bars.bottom
                    || content.getPaddingLeft() != bars.left
                    || content.getPaddingRight() != bars.right) {
                content.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            }
            return insets;
        });
    }

    /** Recreates the activity when the locale change was not applied. */
    private void recreateIfLocaleStale() {
        if (isFinishing() || isDestroyed()) {
            return;
        }
        Locale want = AudioApp.locales(tokens.language()).get(0);
        if (want == null) {
            return;
        }
        Locale have = getResources().getConfiguration().getLocales().get(0);
        if (have == null || !want.getLanguage().equals(have.getLanguage())) {
            recreate();
        }
    }

    /**
     * Applies a theme choice and makes sure it is visible immediately.
     *
     * {@link AppCompatDelegate} recreates the activity itself on most devices,
     * but the timing is not dependable for every transition: switching from
     * "system" to "dark" was observed doing nothing until the user picked the
     * same value a second time. We therefore recreate ourselves as a fallback;
     * the posted check bails out on a destroyed instance, so an activity is
     * never recreated twice.
     */
    private void applyThemeSelection(String theme) {
        String previous = tokens.themeMode();
        if (theme.equals(previous)) {
            return;
        }
        tokens.setThemeMode(theme);
        // The sheet stays open behind the dialog, so refresh its row right
        // here. Waiting for a recreate would leave the old label on screen and
        // make the change look ignored.
        if (themeValueView != null) {
            setTextIfChanged(themeValueView, themeLabel(theme));
        }

        // Keep the delegate in sync even when nothing is redrawn.
        AppCompatDelegate.setDefaultNightMode(AudioApp.nightMode(theme));

        // A recreate is needed only when the light/dark appearance changes.
        if (isDarkNow() == wantsDark(theme)) {
            return;
        }
        reopenAfterChange();
    }

    /** Toggles the independent device-colors flag and recreates if needed. */
    private void applyDynamicColorsSelection(boolean enabled) {
        if (enabled == tokens.dynamicColors()
                || !DynamicColors.isDynamicColorAvailable()) {
            return;
        }
        tokens.setDynamicColors(enabled);
        reopenAfterChange();
    }

    /** Recreates through the safe fallback and reopens the sheet afterwards. */
    private void reopenAfterChange() {
        reopenSettingsAfterChange = true;
        if (!themeRecreatePosted) {
            themeRecreatePosted = true;
            handler.postDelayed(this::recreateForTheme, 300);
        }
    }

    /**
     * Recreate fallback for a theme change. The delegate recreates on most
     * devices, but its timing is not dependable for every transition; a
     * destroyed instance bails out here, so an activity is never recreated
     * twice and the back stack stays single.
     */
    private void recreateForTheme() {
        if (isFinishing() || isDestroyed()) {
            return;
        }
        recreate();
    }

    /** True when the current configuration is dark. */
    private boolean isDarkNow() {
        return (getResources().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** True when the stored theme mode resolves to dark right now. */
    private boolean wantsDark() {
        return wantsDark(tokens.themeMode());
    }

    private boolean wantsDark(String theme) {
        if (TokenStore.THEME_DARK.equals(theme)) {
            return true;
        }
        if (TokenStore.THEME_LIGHT.equals(theme)) {
            return false;
        }
        return systemIsDark();
    }

    /** The device's own night mode, unaffected by the app's override. */
    private static boolean systemIsDark() {
        return (Resources.getSystem().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    private static void setTextIfChanged(TextView view, CharSequence text) {
        if (!view.getText().toString().contentEquals(text)) {
            view.setText(text);
        }
    }

    private static void setColorIfChanged(TextView view, int color) {
        if (view.getCurrentTextColor() != color) {
            view.setTextColor(color);
        }
    }

    private void setupListeners() {
        startButton.setOnClickListener(v -> {
            startButton.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY);
            if (ServiceState.running) {
                setUserStopped(true);
                RecordService.stop(this);
            } else if (missingPermissions().isEmpty()) {
                setUserStopped(false);
                RecordService.start(this);
            } else {
                ActivityCompat.requestPermissions(this,
                        missingPermissions().toArray(new String[0]), REQUEST_PERMISSIONS);
            }
        });

        wifiSwitch.setOnCheckedChangeListener((buttonView, isChecked) -> {
            if (syncingUi || isChecked == tokens.transportWifi()) {
                return;
            }
            // Turning Wi-Fi off while a client is streaming drops that
            // connection: ask first. The switch is put back on the real value
            // (and updateUi keeps it there) until the user confirms.
            if (!isChecked && ServiceState.running && ServiceState.wifiEnabled
                    && ServiceState.wifiClients > 0) {
                syncWifiSwitch();
                confirmDisableWifi();
                return;
            }
            applyWifiPreference(isChecked);
        });

        muteButton.setOnClickListener(v -> {
            boolean muted = !tokens.muted();
            tokens.setMuted(muted);
            ServiceState.muted = muted;
            updateMuteUi();
        });

        codeView.setOnLongClickListener(v -> copyPairingCode());
        addressView.setOnClickListener(v -> copyAddress());
        newCodeButton.setOnClickListener(v -> {
            if (!ServiceState.running || !ServiceState.wifiEnabled) {
                Snackbar.make(findViewById(R.id.root),
                        R.string.code_requires_service, Snackbar.LENGTH_SHORT).show();
                return;
            }
            RecordService.newPairingCode(this);
            Snackbar.make(findViewById(R.id.root),
                    R.string.code_refreshed, Snackbar.LENGTH_SHORT).show();
        });

        // The floating bubble shows the same percentage as the header, always
        // with ASCII digits and an LTR isolate even in Arabic/RTL.
        gainSlider.setLabelFormatter(value -> ltr(gainPercentText(sliderToGain(value))));
        gainSlider.setValue(gainToSlider(tokens.gain()));
        updateGainLabel(tokens.gain());
        gainSlider.addOnChangeListener((slider, value, fromUser) -> {
            float gain = sliderToGain(value);
            updateGainLabel(gain);
            if (!fromUser) {
                return;
            }
            tokens.setGain(gain);
            ServiceState.gain = gain;
        });
    }

    private void applyWifiPreference(boolean wifi) {
        tokens.setTransportWifi(wifi);
        // Changing the switch never starts the service on its own; only reload
        // it if the service is already running.
        if (ServiceState.running) {
            RecordService.reload(this);
        }
        updateUi();
        syncWifiSwitch();
    }

    private void confirmDisableWifi() {
        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.wifi_off_title)
                .setMessage(R.string.wifi_off_message)
                .setPositiveButton(R.string.wifi_off_confirm,
                        (d, which) -> applyWifiPreference(false))
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    /** Aligns the switch with the stored preference without firing its listener. */
    private void syncWifiSwitch() {
        if (wifiSwitch == null) {
            return;
        }
        boolean on = tokens.transportWifi();
        if (wifiSwitch.isChecked() == on) {
            return;
        }
        syncingUi = true;
        wifiSwitch.setChecked(on);
        syncingUi = false;
    }

    private static float clampGain(float gain) {
        return Math.max(0f, Math.min(GAIN_MAX, gain));
    }

    /** Maps the stored 0..8 gain onto the centre-normalised 0..4 UI slider. */
    private static float gainToSlider(float gain) {
        float clamped = clampGain(gain);
        float position = clamped <= 1f
                ? clamped * SLIDER_MID
                : SLIDER_MID + (clamped - 1f) * ((SLIDER_MAX - SLIDER_MID) / (GAIN_MAX - 1f));
        return Math.round(position / SLIDER_STEP) * SLIDER_STEP;
    }

    /** Maps a 0..4 UI slider position back to the stored 0..8 gain. */
    private static float sliderToGain(float position) {
        float clamped = Math.max(0f, Math.min(SLIDER_MAX, position));
        if (clamped <= SLIDER_MID) {
            return clamped / SLIDER_MID;
        }
        return 1f + (clamped - SLIDER_MID) * ((GAIN_MAX - 1f) / (SLIDER_MAX - SLIDER_MID));
    }

    /** LTR isolate so numbers, codes, addresses and percent keep their order in RTL. */
    private static String ltr(String value) {
        return "\u2066" + value + "\u2069";
    }

    /** ASCII percentage for a gain value, e.g. "0%", "100%", "800%". */
    private static String gainPercentText(float gain) {
        return String.format(Locale.US, "%d%%", Math.round(gain * 100f));
    }

    private void updateGainLabel(float gain) {
        String percentText = gainPercentText(gain);
        String text = ltr(percentText);
        if (!text.contentEquals(gainValueView.getText())) {
            gainValueView.setText(text);
        }
        String description = getString(R.string.input_level) + " " + percentText;
        if (!TextUtils.equals(description, gainSlider.getContentDescription())) {
            gainSlider.setContentDescription(description);
        }
        if (!TextUtils.equals(percentText, ViewCompat.getStateDescription(gainSlider))) {
            ViewCompat.setStateDescription(gainSlider, percentText);
        }
    }

    /** Renders the single circular mute control from the persisted state. */
    private void updateMuteUi() {
        boolean muted = tokens.muted();
        if (muteUiReady && muted == targetMuted) {
            if (muteAnimator != null && !animationsEnabled()) {
                stopMuteAnimation();
            }
            return;
        }
        targetMuted = muted;
        cancelMuteAnimator();
        resetMuteButtonTransform();
        if (!muteUiReady) {
            muteUiReady = true;
            renderedMuted = muted;
            applyMuteVisual(muted);
            return;
        }
        if (!resumed || !animationsEnabled()) {
            renderedMuted = muted;
            applyMuteVisual(muted);
            return;
        }
        startMuteSwap(muted);
    }

    private void applyMuteVisual(boolean muted) {
        int bgAttr = muted
                ? com.google.android.material.R.attr.colorError
                : com.google.android.material.R.attr.colorSecondaryContainer;
        int fgAttr = muted
                ? com.google.android.material.R.attr.colorOnError
                : com.google.android.material.R.attr.colorOnSecondaryContainer;
        muteButton.setIconResource(muted
                ? R.drawable.ic_microphone_off
                : R.drawable.ic_microphone);
        muteButton.setBackgroundTintList(ColorStateList.valueOf(
                MaterialColors.getColor(muteButton, bgAttr)));
        muteButton.setIconTint(ColorStateList.valueOf(
                MaterialColors.getColor(muteButton, fgAttr)));
        muteButton.setContentDescription(getString(muted
                ? R.string.mute_button_desc_muted
                : R.string.mute_button_desc_unmuted));
        setTextIfChanged(muteLabelView, getString(muted
                ? R.string.mute_button_label_muted
                : R.string.mute_button_label_unmuted));
        setColorIfChanged(muteLabelView, MaterialColors.getColor(muteLabelView, muted
                ? com.google.android.material.R.attr.colorError
                : com.google.android.material.R.attr.colorOnSurfaceVariant));
    }

    private void startMuteSwap(final boolean finalMuted) {
        ValueAnimator animator = ValueAnimator.ofFloat(0f, 1f);
        animator.setDuration(MUTE_SWAP_MS);
        animator.setInterpolator(new LinearInterpolator());
        muteAnimatorSwapped = false;
        animator.addUpdateListener(animation -> {
            float f = (float) animation.getAnimatedValue();
            if (f < 0.5f) {
                float p = f / 0.5f;
                float scale = 1f - 0.14f * p;
                muteButton.setScaleX(scale);
                muteButton.setScaleY(scale);
                muteButton.setAlpha(1f - 0.55f * p);
            } else {
                if (!muteAnimatorSwapped) {
                    muteAnimatorSwapped = true;
                    renderedMuted = finalMuted;
                    applyMuteVisual(finalMuted);
                }
                float p = (f - 0.5f) / 0.5f;
                float scale = 0.86f + 0.14f * p;
                muteButton.setScaleX(scale);
                muteButton.setScaleY(scale);
                muteButton.setAlpha(0.45f + 0.55f * p);
            }
        });
        animator.addListener(new AnimatorListenerAdapter() {
            @Override
            public void onAnimationEnd(Animator animation) {
                if (animation != muteAnimator) {
                    return;
                }
                muteAnimator = null;
                if (!muteAnimatorSwapped) {
                    muteAnimatorSwapped = true;
                    renderedMuted = finalMuted;
                    applyMuteVisual(finalMuted);
                }
                resetMuteButtonTransform();
            }
        });
        muteAnimator = animator;
        animator.start();
    }

    private void cancelMuteAnimator() {
        ValueAnimator animator = muteAnimator;
        muteAnimator = null;
        if (animator != null) {
            animator.cancel();
        }
    }

    private void resetMuteButtonTransform() {
        if (muteButton == null) {
            return;
        }
        muteButton.setScaleX(1f);
        muteButton.setScaleY(1f);
        muteButton.setAlpha(1f);
    }

    private void stopMuteAnimation() {
        cancelMuteAnimator();
        if (muteUiReady && renderedMuted != targetMuted && muteButton != null) {
            renderedMuted = targetMuted;
            applyMuteVisual(targetMuted);
        }
        resetMuteButtonTransform();
    }

    /** Applies ON/OFF colors, icon tint and label immediately, untransformed. */
    private void applyStartButtonVisual(boolean running) {
        if (startButton == null) {
            return;
        }
        applyStartColors(running, startBackgroundColor(running),
                startForegroundColor(running), startStrokeColor(running),
                startStrokeWidth(running));
        startCurrentIconRotation = 0f;
        startCurrentIconScale = 1f;
        if (startIcon != null) {
            startIcon.resetTransform();
        }
    }

    private int startBackgroundColor(boolean running) {
        return MaterialColors.getColor(startButton, running
                ? com.google.android.material.R.attr.colorPrimary
                : com.google.android.material.R.attr.colorSurfaceContainerHighest);
    }

    private int startForegroundColor(boolean running) {
        return MaterialColors.getColor(startButton, running
                ? com.google.android.material.R.attr.colorOnPrimary
                : com.google.android.material.R.attr.colorOnSurfaceVariant);
    }

    private int startStrokeColor(boolean running) {
        int outline = MaterialColors.getColor(startButton,
                com.google.android.material.R.attr.colorOutline);
        // Keep the same RGB while fading the stroke's alpha so the border
        // does not darken while cross-fading between ON and OFF.
        return running ? withAlpha(outline, 0f) : outline;
    }

    private float startStrokeWidth(boolean running) {
        if (running) {
            return 0f;
        }
        float density = startButton.getResources().getDisplayMetrics().density;
        return Math.round(density);
    }

    /** Applies exact button colours, stroke, label and icon tint. */
    private void applyStartColors(boolean running, int background, int foreground,
            int stroke, float strokeWidth) {
        if (startButton == null) {
            return;
        }
        startCurrentBgColor = background;
        startCurrentFgColor = foreground;
        startCurrentStrokeColor = stroke;
        startCurrentStrokeWidth = strokeWidth;
        startButton.setBackgroundTintList(ColorStateList.valueOf(background));
        startButton.setTextColor(foreground);
        startButton.setIconTint(ColorStateList.valueOf(foreground));
        startButton.setStrokeColor(ColorStateList.valueOf(stroke));
        startButton.setStrokeWidth(Math.round(strokeWidth));
        setTextIfChanged(startButton, getText(running
                ? R.string.action_stop_service
                : R.string.action_start));
    }

    /**
     * Plays one shot of the start/stop transition: the colours and stroke
     * cross-fade while only the power icon snaps upright with a short
     * rotation/scale-in. The button container itself is never transformed.
     */
    private void animateStartState(final boolean running) {
        if (startButton == null) {
            return;
        }
        if (!animationsEnabled()) {
            cancelStartAnimators();
            applyStartButtonVisual(running);
            return;
        }
        final int fromBg = startCurrentBgColor;
        final int fromFg = startCurrentFgColor;
        final int fromStroke = startCurrentStrokeColor;
        final float fromStrokeWidth = startCurrentStrokeWidth;
        final int toBg = startBackgroundColor(running);
        final int toFg = startForegroundColor(running);
        final int toStroke = startStrokeColor(running);
        final float toStrokeWidth = startStrokeWidth(running);
        boolean iconAtRest = startCurrentIconRotation == 0f && startCurrentIconScale == 1f;
        final float fromRotation = iconAtRest
                ? (running ? -START_ICON_ANGLE : START_ICON_ANGLE)
                : startCurrentIconRotation;
        final float fromScale = iconAtRest ? START_ICON_MIN_SCALE : startCurrentIconScale;
        cancelStartAnimators();

        final ArgbEvaluator evaluator = new ArgbEvaluator();
        startLabelSwapped = false;
        ValueAnimator colorAnimator = ValueAnimator.ofFloat(0f, 1f);
        colorAnimator.setDuration(START_COLOR_MS);
        colorAnimator.setInterpolator(new DecelerateInterpolator());
        colorAnimator.addUpdateListener(animation -> {
            float f = (float) animation.getAnimatedValue();
            int background = (Integer) evaluator.evaluate(f, fromBg, toBg);
            int foreground = (Integer) evaluator.evaluate(f, fromFg, toFg);
            int stroke = (Integer) evaluator.evaluate(f, fromStroke, toStroke);
            float strokeWidth = fromStrokeWidth
                    + (toStrokeWidth - fromStrokeWidth) * f;
            startCurrentBgColor = background;
            startCurrentFgColor = foreground;
            startCurrentStrokeColor = stroke;
            startCurrentStrokeWidth = strokeWidth;
            startButton.setBackgroundTintList(ColorStateList.valueOf(background));
            startButton.setStrokeColor(ColorStateList.valueOf(stroke));
            startButton.setStrokeWidth(Math.round(strokeWidth));
            startButton.setIconTint(ColorStateList.valueOf(foreground));
            if (f >= START_TEXT_SWAP_AT && !startLabelSwapped) {
                startLabelSwapped = true;
                setTextIfChanged(startButton, getText(running
                        ? R.string.action_stop_service
                        : R.string.action_start));
            }
            float textAlpha = f < START_TEXT_SWAP_AT
                    ? 1f - f / START_TEXT_SWAP_AT
                    : (f - START_TEXT_SWAP_AT) / (1f - START_TEXT_SWAP_AT);
            startButton.setTextColor(withAlpha(foreground, textAlpha));
        });
        colorAnimator.addListener(new AnimatorListenerAdapter() {
            @Override
            public void onAnimationEnd(Animator animation) {
                if (animation != startColorAnimator) {
                    return;
                }
                startColorAnimator = null;
                applyStartColors(running, toBg, toFg, toStroke, toStrokeWidth);
            }
        });
        startColorAnimator = colorAnimator;
        colorAnimator.start();

        if (startIcon == null) {
            return;
        }
        ValueAnimator iconAnimator = ValueAnimator.ofFloat(0f, 1f);
        iconAnimator.setDuration(START_ICON_MS);
        iconAnimator.setInterpolator(new DecelerateInterpolator());
        iconAnimator.addUpdateListener(animation -> {
            if (startIcon == null) {
                return;
            }
            float f = (float) animation.getAnimatedValue();
            float rotation = fromRotation * (1f - f);
            float scale = fromScale + (1f - fromScale) * f;
            startCurrentIconRotation = rotation;
            startCurrentIconScale = scale;
            startIcon.setTransform(rotation, scale);
        });
        iconAnimator.addListener(new AnimatorListenerAdapter() {
            @Override
            public void onAnimationEnd(Animator animation) {
                if (animation != startIconAnimator) {
                    return;
                }
                startIconAnimator = null;
                startCurrentIconRotation = 0f;
                startCurrentIconScale = 1f;
                if (startIcon != null) {
                    startIcon.resetTransform();
                }
            }
        });
        startIconAnimator = iconAnimator;
        iconAnimator.start();
    }

    private static int withAlpha(int color, float alpha) {
        float sourceAlpha = Color.alpha(color) / 255f;
        float clamped = Math.max(0f, Math.min(1f, alpha)) * sourceAlpha;
        int a = Math.round(255f * clamped);
        return (color & 0x00FFFFFF) | (a << 24);
    }

    private void cancelStartAnimators() {
        ValueAnimator color = startColorAnimator;
        startColorAnimator = null;
        if (color != null) {
            color.cancel();
        }
        ValueAnimator icon = startIconAnimator;
        startIconAnimator = null;
        if (icon != null) {
            icon.cancel();
        }
    }

    private boolean startAnimationsActive() {
        return startColorAnimator != null || startIconAnimator != null;
    }

    /** Cancels running transitions and snaps to the last requested state. */
    private void stopStartAnimations() {
        cancelStartAnimators();
        startLabelSwapped = false;
        if (startUiReady && startButton != null) {
            applyStartButtonVisual(renderedRunning);
        }
    }

    /** False when the system asks for reduced motion (animator scale 0). */
    private boolean animationsEnabled() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            return ValueAnimator.areAnimatorsEnabled();
        }
        try {
            return Settings.Global.getFloat(getContentResolver(),
                    Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f;
        } catch (Exception ignored) {
            return true;
        }
    }

    private void setupToolbar() {
        com.google.android.material.appbar.MaterialToolbar toolbar = findViewById(R.id.toolbar);
        allowWrappedSubtitle(toolbar);
        toolbar.inflateMenu(R.menu.toolbar_menu);
        toolbar.setOnMenuItemClickListener(item -> {
            if (item.getItemId() == R.id.action_settings) {
                showSettingsSheet();
                return true;
            }
            return false;
        });
    }

    /**
     * The toolbar builds its subtitle as a single-line TextView with an end
     * ellipsis, so the English tagline ("Your phone, a microphone for your
     * computer") was cut off on a phone-width screen. Allowing two lines shows
     * the whole sentence; the shorter Arabic tagline still fits on one line.
     */
    private static void allowWrappedSubtitle(
            com.google.android.material.appbar.MaterialToolbar toolbar) {
        CharSequence subtitle = toolbar.getSubtitle();
        if (TextUtils.isEmpty(subtitle)) {
            return;
        }
        for (int i = 0; i < toolbar.getChildCount(); i++) {
            View child = toolbar.getChildAt(i);
            if (!(child instanceof TextView)) {
                continue;
            }
            TextView textView = (TextView) child;
            if (!TextUtils.equals(textView.getText(), subtitle)) {
                continue;
            }
            textView.setSingleLine(false);
            textView.setMaxLines(2);
            textView.setEllipsize(TextUtils.TruncateAt.END);
            // A wrapped tagline ends flush against the toolbar's bottom edge:
            // the subtitle TextView has no bottom padding of its own. Give it a
            // small gap; the one-line Arabic tagline gets the same breathing
            // room, which reads better anyway.
            int bottom = Math.round(12 * textView.getResources().getDisplayMetrics().density);
            textView.setPaddingRelative(textView.getPaddingStart(), textView.getPaddingTop(),
                    textView.getPaddingEnd(), bottom);
            return;
        }
    }

    // ------------------------------------------------------------------
    // Bottom sheets
    // ------------------------------------------------------------------

    private void showSettingsSheet() {
        View content = LayoutInflater.from(this).inflate(R.layout.sheet_settings, null);
        TextView languageValue = content.findViewById(R.id.languageValueView);
        TextView themeValue = content.findViewById(R.id.themeValueView);
        TextView deviceNameValue = content.findViewById(R.id.deviceNameValueView);
        TextView pairedDevicesValue = content.findViewById(R.id.pairedDevicesValueView);
        languageValue.setText(languageLabel(tokens.language()));
        themeValueView = themeValue;
        themeValue.setText(themeLabel(tokens.themeMode()));
        deviceNameValue.setText(tokens.deviceName());
        pairedDevicesValue.setText(ltr(String.format(Locale.US, "%d", tokens.tokens().size())));

        MaterialSwitch dynamicSwitch = content.findViewById(R.id.dynamicColorsSwitch);
        TextView dynamicHint = content.findViewById(R.id.dynamicColorsHintView);
        View dynamicRow = content.findViewById(R.id.rowDynamicColors);
        boolean dynamicAvailable = DynamicColors.isDynamicColorAvailable();
        dynamicSwitch.setChecked(dynamicAvailable && tokens.dynamicColors());
        dynamicHint.setText(dynamicAvailable
                ? R.string.settings_dynamic_colors_hint
                : R.string.dynamic_colors_unavailable);
        dynamicSwitch.setEnabled(dynamicAvailable);
        dynamicRow.setClickable(dynamicAvailable);
        dynamicRow.setFocusable(dynamicAvailable);
        if (!dynamicAvailable) {
            dynamicRow.setAlpha(0.6f);
        }
        dynamicSwitch.setOnCheckedChangeListener((buttonView, isChecked) ->
                applyDynamicColorsSelection(isChecked));
        dynamicRow.setOnClickListener(v -> {
            if (dynamicAvailable) {
                dynamicSwitch.toggle();
            }
        });

        View diagnosticsContent = content.findViewById(R.id.diagnosticsContent);
        View diagnosticsArrow = content.findViewById(R.id.diagnosticsExpandIcon);
        content.findViewById(R.id.rowDiagnostics).setOnClickListener(v -> {
            boolean open = diagnosticsContent.getVisibility() != View.VISIBLE;
            diagnosticsContent.setVisibility(open ? View.VISIBLE : View.GONE);
            diagnosticsArrow.setRotation(open ? 180f : 0f);
            diagnosticsArrow.setContentDescription(getString(open
                    ? R.string.action_collapse
                    : R.string.action_expand));
            if (open) {
                renderStats(true);
            }
        });

        sourceView = content.findViewById(R.id.sourceView);
        certFingerprintValueView = content.findViewById(R.id.certFingerprintValueView);
        renderFingerprint();
        renderStats(true);

        BottomSheetDialog dialog = new BottomSheetDialog(this);
        dialog.setContentView(content);
        // The picker dialogs float above this sheet instead of replacing it; only
        // rows that leave the app (battery settings, about) close the sheet.
        content.findViewById(R.id.rowLanguage).setOnClickListener(v -> showLanguageDialog());
        content.findViewById(R.id.rowTheme).setOnClickListener(v -> showThemeDialog());
        content.findViewById(R.id.rowDeviceName).setOnClickListener(v -> showDeviceNameDialog());
        content.findViewById(R.id.rowPairedDevices).setOnClickListener(v -> showUnpairDialog());
        content.findViewById(R.id.rowCertFingerprint).setOnClickListener(v -> showCertFingerprintDialog());
        content.findViewById(R.id.rowBattery).setOnClickListener(v -> {
            dialog.dismiss();
            tokens.setBatteryAcknowledged(true);
            openBatterySettings();
        });
        content.findViewById(R.id.rowAbout).setOnClickListener(v -> {
            dialog.dismiss();
            showAboutSheet();
        });
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) {
            content.findViewById(R.id.rowBattery).setVisibility(View.GONE);
        }
        dialog.setOnDismissListener(d -> {
            if (sourceView == content.findViewById(R.id.sourceView)) {
                sourceView = null;
            }
            if (certFingerprintValueView == content.findViewById(R.id.certFingerprintValueView)) {
                certFingerprintValueView = null;
            }
            if (themeValueView == content.findViewById(R.id.themeValueView)) {
                themeValueView = null;
            }
        });
        dialog.show();
    }

    private void showLanguageDialog() {
        final String[] values = {"system", "en", "ar"};
        int checked = 0;
        for (int i = 0; i < values.length; i++) {
            if (values[i].equals(tokens.language())) {
                checked = i;
                break;
            }
        }
        String[] labels = {
                getString(R.string.language_system),
                getString(R.string.language_english),
                getString(R.string.language_arabic)
        };
        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.settings_language)
                .setSingleChoiceItems(labels, checked, (d, which) -> {
                    tokens.setLanguage(values[which]);
                    reopenSettingsAfterChange = true;
                    AppCompatDelegate.setApplicationLocales(AudioApp.locales(values[which]));
                    d.dismiss();
                    // Some devices do not recreate for a locale change. If the
                    // configuration still has the old locale, force it so the
                    // new language is visible immediately.
                    handler.postDelayed(this::recreateIfLocaleStale, 150);
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private void showThemeDialog() {
        // Theme mode only: system, light or dark. Device colors are a separate
        // switch in the settings sheet and work with every mode.
        final String[] values = {
                TokenStore.THEME_SYSTEM,
                TokenStore.THEME_LIGHT,
                TokenStore.THEME_DARK
        };
        String[] labels = {
                getString(R.string.theme_system),
                getString(R.string.theme_light),
                getString(R.string.theme_dark)
        };
        int checked = 0;
        for (int i = 0; i < values.length; i++) {
            if (values[i].equals(tokens.themeMode())) {
                checked = i;
                break;
            }
        }

        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.settings_theme)
                .setSingleChoiceItems(labels, checked, (d, which) -> {
                    d.dismiss();
                    applyThemeSelection(values[which]);
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private void showDeviceNameDialog() {
        EditText input = new EditText(this);
        input.setText(tokens.deviceName());
        input.setSingleLine(true);
        input.setSelectAllOnFocus(true);
        input.setHint(R.string.device_name_hint);
        int pad = Math.round(24 * getResources().getDisplayMetrics().density);
        input.setPadding(pad, pad / 2, pad, pad / 2);

        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.settings_device_name)
                .setView(input)
                .setPositiveButton(android.R.string.ok, (d, which) -> {
                    tokens.setDeviceName(input.getText().toString());
                    if (ServiceState.running) {
                        RecordService.reload(this);
                    }
                    Snackbar.make(findViewById(R.id.root), R.string.device_name_saved, Snackbar.LENGTH_SHORT).show();
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private void showUnpairDialog() {
        int count = tokens.tokens().size();
        if (count == 0) {
            new MaterialAlertDialogBuilder(this)
                    .setTitle(R.string.settings_paired_devices)
                    .setMessage(R.string.unpair_none)
                    .setPositiveButton(android.R.string.ok, null)
                    .show();
            return;
        }
        String countText = ltr(String.format(Locale.US, "%d", count));
        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.unpair_all_title)
                .setMessage(getResources().getQuantityString(
                        R.plurals.unpair_all_message, count, countText))
                .setPositiveButton(R.string.unpair_all, (d, which) -> {
                    // Revoke here so it also works when the service is
                    // stopped (then there are no live sessions to drop).
                    tokens.removeAll();
                    if (ServiceState.running) {
                        RecordService.unpairAll(this);
                    }
                    Snackbar.make(findViewById(R.id.root), R.string.unpair_all_done, Snackbar.LENGTH_SHORT).show();
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private void showCertFingerprintDialog() {
        String fingerprint = ServiceState.certFingerprint;
        if (fingerprint.isEmpty()) {
            return;
        }
        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.cert_fingerprint_title)
                .setMessage(getString(R.string.cert_fingerprint_message,
                        ltr(formatFingerprint(fingerprint))))
                .setPositiveButton(android.R.string.ok, null)
                .show();
    }

    /** Short display form, e.g. "a1b2c3d4e5f60718…". */
    private static String shortFingerprint(String fingerprint) {
        if (fingerprint.length() <= 20) {
            return fingerprint;
        }
        return fingerprint.substring(0, 16) + "…";
    }

    /** Colon-separated uppercase form, e.g. "A1:B2:…", for visual comparison. */
    private static String formatFingerprint(String fingerprint) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < fingerprint.length(); i += 2) {
            if (i > 0) {
                sb.append(':');
            }
            sb.append(fingerprint, i, Math.min(i + 2, fingerprint.length()));
        }
        return sb.toString().toUpperCase(Locale.US);
    }

    private String languageLabel(String language) {
        if ("ar".equals(language)) {
            return getString(R.string.language_arabic);
        }
        if ("en".equals(language)) {
            return getString(R.string.language_english);
        }
        return getString(R.string.language_system);
    }

    private String themeLabel(String theme) {
        if (TokenStore.THEME_LIGHT.equals(theme)) {
            return getString(R.string.theme_light);
        }
        if (TokenStore.THEME_DARK.equals(theme)) {
            return getString(R.string.theme_dark);
        }
        return getString(R.string.theme_system);
    }

    private void showAboutSheet() {
        View content = LayoutInflater.from(this).inflate(R.layout.sheet_about, null);
        TextView versionView = content.findViewById(R.id.versionView);
        String version;
        try {
            version = getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException e) {
            version = "";
        }
        versionView.setText(getString(R.string.about_version, ltr(version == null ? "" : version)));

        setupCollapsibleHelp(content, R.id.helpHowToHeader, R.id.helpHowToBody,
                R.id.helpHowToExpand);
        setupCollapsibleHelp(content, R.id.helpBatteryHeader, R.id.helpBatteryBody,
                R.id.helpBatteryExpand);
        setupCollapsibleHelp(content, R.id.helpFirstTimeHeader, R.id.helpFirstTimeBody,
                R.id.helpFirstTimeExpand);

        BottomSheetDialog dialog = new BottomSheetDialog(this);
        dialog.setContentView(content);
        dialog.show();
    }

    /** Wires a closed-by-default help row: header toggles its body and arrow. */
    private void setupCollapsibleHelp(View content, int headerId, int bodyId, int arrowId) {
        View body = content.findViewById(bodyId);
        View arrow = content.findViewById(arrowId);
        content.findViewById(headerId).setOnClickListener(v -> {
            boolean open = body.getVisibility() != View.VISIBLE;
            body.setVisibility(open ? View.VISIBLE : View.GONE);
            arrow.setRotation(open ? 180f : 0f);
            arrow.setContentDescription(getString(open
                    ? R.string.action_collapse
                    : R.string.action_expand));
        });
    }

    // ------------------------------------------------------------------
    // State rendering
    // ------------------------------------------------------------------

    private static String formatCount(long count) {
        return ltr(String.format(Locale.US, "%d", count));
    }

    /** Human wording for the remaining pairing time, with ASCII digits. */
    private String minutesText(int minutes) {
        if (minutes <= 0) {
            return getString(R.string.minutes_zero);
        }
        return getResources().getQuantityString(
                R.plurals.minutes_left, minutes, formatCount(minutes));
    }

    private void renderFingerprint() {
        TextView view = certFingerprintValueView;
        if (view == null) {
            return;
        }
        String fingerprint = ServiceState.certFingerprint;
        setTextIfChanged(view, fingerprint.isEmpty()
                ? "—"
                : ltr(shortFingerprint(fingerprint)));
    }

    /**
     * Renders the source/frames/dropped line in the diagnostics section, but at
     * most once per {@link #STATS_INTERVAL_MS} unless forced. Everything on the
     * home screen still follows the 500 ms poller; only this counter changes
     * continuously while audio flows, and writing it every poll kept the window
     * from ever going accessibility-idle (which breaks `uiautomator dump`).
     * The view is null while the settings sheet is closed.
     */
    private void renderStats(boolean force) {
        TextView view = sourceView;
        if (view == null) {
            return;
        }
        String source = ServiceState.source.isEmpty()
                ? getString(R.string.source_default)
                : ltr(ServiceState.source);
        String text = getString(R.string.source_info, source,
                formatCount(ServiceState.frames),
                formatCount(ServiceState.dropped));
        if (!force) {
            if (text.equals(lastStatsText)) {
                return;
            }
            long now = SystemClock.uptimeMillis();
            if (now - lastStatsAt < STATS_INTERVAL_MS) {
                return;
            }
            lastStatsAt = now;
        } else {
            lastStatsAt = SystemClock.uptimeMillis();
        }
        lastStatsText = text;
        view.setText(text);
    }

    private void updateUi() {
        if (statusView == null) {
            return;
        }
        boolean running = ServiceState.running;
        boolean wifi = ServiceState.wifiEnabled;
        String address = ServiceState.address;
        int port = ServiceState.port;
        boolean wifiPref = tokens.transportWifi();

        int onlineColor = MaterialColors.getColor(statusView,
                com.google.android.material.R.attr.colorPrimary);
        int idleColor = MaterialColors.getColor(statusView,
                com.google.android.material.R.attr.colorOnSurfaceVariant);

        if (running && ServiceState.clients > 0) {
            setTextIfChanged(statusView, getText(R.string.status_connected));
            setColorIfChanged(statusView, onlineColor);
        } else if (running) {
            setTextIfChanged(statusView, getText(R.string.status_ready));
            setColorIfChanged(statusView, idleColor);
        } else {
            setTextIfChanged(statusView, getText(R.string.status_stopped));
            setColorIfChanged(statusView, idleColor);
        }

        if (wifi && !address.isEmpty()) {
            // Left-to-right isolate around "IP:PORT": the address itself is
            // not bidi-reversed in an RTL layout.
            setTextIfChanged(addressView,
                    ltr(address + ":" + String.format(Locale.US, "%d", port)));
        } else if (!wifiPref) {
            setTextIfChanged(addressView, getText(R.string.address_adb));
        } else {
            setTextIfChanged(addressView, getText(R.string.address_unavailable));
        }

        String code = ServiceState.pairingCode;
        boolean showCode = running && wifi && code != null && !code.isEmpty();
        if (showCode) {
            // Left-to-right isolate: without it the Arabic (RTL) paragraph
            // reorders the two number runs and "123 456" is shown as
            // "456 123", which no longer matches what copying yields.
            String pretty = code.length() == 6
                    ? ltr(code.substring(0, 3) + " " + code.substring(3))
                    : ltr(code);
            setTextIfChanged(codeView, pretty);
            long left = ServiceState.pairingExpiresAt - System.currentTimeMillis();
            int minutes = (int) Math.max(0, left / 60000);
            setTextIfChanged(pairingExpiryView, minutesText(minutes));
            if (pairingSection.getVisibility() != View.VISIBLE) {
                pairingSection.setVisibility(View.VISIBLE);
            }
            if (pairingUnavailableView.getVisibility() != View.GONE) {
                pairingUnavailableView.setVisibility(View.GONE);
            }
        } else {
            if (pairingSection.getVisibility() != View.GONE) {
                pairingSection.setVisibility(View.GONE);
            }
            int message;
            if (!running) {
                message = R.string.pairing_unavailable_stopped;
            } else if (!wifiPref) {
                message = R.string.pairing_unavailable_adb;
            } else {
                message = R.string.pairing_unavailable_wifi;
            }
            setTextIfChanged(pairingUnavailableView, getText(message));
            if (pairingUnavailableView.getVisibility() != View.VISIBLE) {
                pairingUnavailableView.setVisibility(View.VISIBLE);
            }
        }

        renderStats(false);
        renderFingerprint();

        String error = ServiceState.error == null ? "" : ServiceState.error;
        if (error.isEmpty()) {
            error = uiError;
        }
        if (!error.isEmpty()) {
            setTextIfChanged(errorView, error);
            if (errorView.getVisibility() != View.VISIBLE) {
                errorView.setVisibility(View.VISIBLE);
            }
        } else if (errorView.getVisibility() != View.GONE) {
            errorView.setVisibility(View.GONE);
        }

        if (!startUiReady) {
            startUiReady = true;
            renderedRunning = running;
            applyStartButtonVisual(running);
        } else if (running != renderedRunning) {
            renderedRunning = running;
            if (resumed && animationsEnabled()) {
                animateStartState(running);
            } else {
                cancelStartAnimators();
                applyStartButtonVisual(running);
            }
        } else if (!animationsEnabled() && startAnimationsActive()) {
            stopStartAnimations();
        }
        if (newCodeButton != null) {
            newCodeButton.setEnabled(wifi && running);
        }

        syncingUi = true;
        if (wifiSwitch.isChecked() != wifiPref) {
            wifiSwitch.setChecked(wifiPref);
        }
        updateMuteUi();
        float sliderValue = gainToSlider(tokens.gain());
        if (Math.abs(gainSlider.getValue() - sliderValue) > 0.001f) {
            gainSlider.setValue(sliderValue);
        }
        updateGainLabel(tokens.gain());
        syncingUi = false;
    }

    // ------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------

    private boolean copyAddress() {
        if (!ServiceState.wifiEnabled || ServiceState.address.isEmpty()) {
            return false;
        }
        String address = ServiceState.address + ":" + ServiceState.port;
        ClipboardManager clipboard = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (clipboard == null) {
            return false;
        }
        clipboard.setPrimaryClip(ClipData.newPlainText(getString(R.string.address_label), address));
        Snackbar.make(findViewById(R.id.root), R.string.address_copied, Snackbar.LENGTH_SHORT).show();
        return true;
    }

    private boolean copyPairingCode() {
        CharSequence current = codeView.getText();
        if (current == null || current.length() == 0 || "—".contentEquals(current)) {
            return false;
        }
        String code = ServiceState.pairingCode;
        if (code == null || code.isEmpty()) {
            return false;
        }
        ClipboardManager clipboard = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (clipboard == null) {
            return false;
        }
        clipboard.setPrimaryClip(ClipData.newPlainText(getString(R.string.pairing_label), code));
        Snackbar.make(findViewById(R.id.root), R.string.code_copied, Snackbar.LENGTH_SHORT).show();
        return true;
    }

    private void showError(String message) {
        uiError = message;
        if (errorView != null) {
            errorView.setText(message);
            errorView.setVisibility(View.VISIBLE);
        }
    }

    private void openBatterySettings() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            try {
                startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
                return;
            } catch (Exception ignored) {
                // fall through to the app details page
            }
        }
        try {
            startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:" + getPackageName())));
        } catch (Exception ignored) {
        }
    }
}
