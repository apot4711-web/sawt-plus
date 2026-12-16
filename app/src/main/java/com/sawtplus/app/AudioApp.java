package com.sawtplus.app;

import android.app.Application;

import androidx.appcompat.app.AppCompatDelegate;
import androidx.core.os.LocaleListCompat;

/**
 * Applies the user's in-app language and theme mode before any activity is
 * created. The theme mode is one of: system (follow the device light/dark
 * mode), light, or dark. Device colors (Material You) are an independent
 * flag, not a fourth mode. The selection is stored in SharedPreferences so it
 * survives process restarts.
 */
public class AudioApp extends Application {
    @Override
    public void onCreate() {
        super.onCreate();
        TokenStore store = new TokenStore(this);
        AppCompatDelegate.setDefaultNightMode(nightMode(store.themeMode()));
        AppCompatDelegate.setApplicationLocales(locales(store.language()));
    }

    static int nightMode(String mode) {
        if (TokenStore.THEME_LIGHT.equals(mode)) {
            return AppCompatDelegate.MODE_NIGHT_NO;
        }
        if (TokenStore.THEME_DARK.equals(mode)) {
            return AppCompatDelegate.MODE_NIGHT_YES;
        }
        return AppCompatDelegate.MODE_NIGHT_FOLLOW_SYSTEM;
    }

    static LocaleListCompat locales(String language) {
        if ("ar".equals(language)) {
            return LocaleListCompat.forLanguageTags("ar");
        }
        if ("en".equals(language)) {
            return LocaleListCompat.forLanguageTags("en");
        }
        return LocaleListCompat.getEmptyLocaleList();
    }
}
