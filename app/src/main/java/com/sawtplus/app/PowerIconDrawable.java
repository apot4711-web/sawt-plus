package com.sawtplus.app;

import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.PorterDuff;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Wraps the power icon so only the icon itself can rotate/scale during the
 * service start/stop toggle. The button container and label never transform.
 *
 * <p>All drawable state (bounds, state, visibility, alpha, colour filter and
 * tint) is forwarded to the wrapped icon, so
 * {@code MaterialButton.setIconTint(...)} keeps working on API 21+.</p>
 */
final class PowerIconDrawable extends Drawable {
    private Drawable inner;
    private final Callback innerCallback = new Callback() {
        @Override
        public void invalidateDrawable(@NonNull Drawable who) {
            invalidateSelf();
        }

        @Override
        public void scheduleDrawable(@NonNull Drawable who, @NonNull Runnable what, long when) {
            scheduleSelf(what, when);
        }

        @Override
        public void unscheduleDrawable(@NonNull Drawable who, @NonNull Runnable what) {
            unscheduleSelf(what);
        }
    };
    private float rotationDegrees;
    private float scale = 1f;

    PowerIconDrawable(@NonNull Drawable inner) {
        this.inner = inner.mutate();
        this.inner.setCallback(innerCallback);
    }

    void setTransform(float rotationDegrees, float scale) {
        if (this.rotationDegrees == rotationDegrees && this.scale == scale) {
            return;
        }
        this.rotationDegrees = rotationDegrees;
        this.scale = scale;
        invalidateSelf();
    }

    void resetTransform() {
        setTransform(0f, 1f);
    }

    @Override
    public void draw(@NonNull Canvas canvas) {
        Rect bounds = getBounds();
        if (bounds.isEmpty()) {
            return;
        }
        int save = canvas.save();
        float cx = bounds.exactCenterX();
        float cy = bounds.exactCenterY();
        canvas.translate(cx, cy);
        canvas.rotate(rotationDegrees);
        canvas.scale(scale, scale);
        canvas.translate(-cx, -cy);
        inner.draw(canvas);
        canvas.restoreToCount(save);
    }

    @Override
    protected void onBoundsChange(@NonNull Rect bounds) {
        inner.setBounds(bounds);
    }

    @Override
    public void setAlpha(int alpha) {
        inner.setAlpha(alpha);
        invalidateSelf();
    }

    @Override
    public int getAlpha() {
        return inner.getAlpha();
    }

    @Override
    public void setColorFilter(@Nullable ColorFilter colorFilter) {
        inner.setColorFilter(colorFilter);
        invalidateSelf();
    }

    @Override
    public Rect getDirtyBounds() {
        Rect bounds = getBounds();
        if (bounds.isEmpty()) {
            return bounds;
        }
        // Rotation/scale can draw outside the normal icon bounds; request a
        // dirty square large enough for the transformed icon.
        float half = (float) Math.hypot(bounds.width(), bounds.height())
                * 0.5f * Math.max(1f, scale) + 1f;
        int halfCeil = (int) Math.ceil(half);
        int cx = bounds.centerX();
        int cy = bounds.centerY();
        return new Rect(cx - halfCeil, cy - halfCeil, cx + halfCeil, cy + halfCeil);
    }

    @Override
    public int getOpacity() {
        return inner.getOpacity();
    }

    @Override
    public boolean setVisible(boolean visible, boolean restart) {
        boolean changed = super.setVisible(visible, restart);
        boolean innerChanged = inner.setVisible(visible, restart);
        return changed || innerChanged;
    }

    @Override
    public boolean setState(@NonNull int[] stateSet) {
        boolean changed = super.setState(stateSet);
        boolean innerChanged = inner.setState(stateSet);
        return changed || innerChanged;
    }

    @Override
    public boolean isStateful() {
        return inner.isStateful();
    }

    @Override
    public int getIntrinsicWidth() {
        return inner.getIntrinsicWidth();
    }

    @Override
    public int getIntrinsicHeight() {
        return inner.getIntrinsicHeight();
    }

    @Override
    public Drawable mutate() {
        super.mutate();
        inner = inner.mutate();
        inner.setCallback(innerCallback);
        return this;
    }

    @Override
    public void setTint(int tintColor) {
        inner.setTint(tintColor);
        invalidateSelf();
    }

    @Override
    public void setTintList(@Nullable ColorStateList tint) {
        inner.setTintList(tint);
        invalidateSelf();
    }

    @Override
    public void setTintMode(@Nullable PorterDuff.Mode tintMode) {
        inner.setTintMode(tintMode);
        invalidateSelf();
    }
}
