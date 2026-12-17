package com.sawtplus.app;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.util.AttributeSet;

import com.google.android.material.color.MaterialColors;
import com.google.android.material.slider.Slider;

/**
 * Material 3 Expressive dotted-track slider.
 *
 * <p>Material Components 1.12.0 already provides the thin vertical handle and
 * the gap around it, but its track is a solid capsule. This subclass keeps the
 * stock Slider for touch, keyboard, accessibility, RTL/LTR math and label
 * handling, and paints the dotted track underneath it. The Material track
 * itself is configured transparent in XML so only our track and its handle
 * remain visible.</p>
 */
public class DottedSlider extends Slider {
    private static final float DOT_RADIUS_DP = 1.75f;
    private static final float DOT_SPACING_DP = 10f;

    private final Paint activeTrackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint inactiveTrackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint activeDotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint inactiveDotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path segmentPath = new Path();

    private boolean colorsReady;
    private float dotRadius;
    private float dotSpacing;

    public DottedSlider(Context context) {
        this(context, null);
    }

    public DottedSlider(Context context, AttributeSet attrs) {
        this(context, attrs, com.google.android.material.R.attr.sliderStyle);
    }

    public DottedSlider(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        float density = context.getResources().getDisplayMetrics().density;
        dotRadius = DOT_RADIUS_DP * density;
        dotSpacing = DOT_SPACING_DP * density;
    }

    private void ensureColors() {
        if (colorsReady) {
            return;
        }
        activeTrackPaint.setColor(MaterialColors.getColor(this,
                com.google.android.material.R.attr.colorPrimary));
        activeDotPaint.setColor(MaterialColors.getColor(this,
                com.google.android.material.R.attr.colorOnPrimary));
        inactiveTrackPaint.setColor(MaterialColors.getColor(this,
                com.google.android.material.R.attr.colorSecondaryContainer));
        inactiveDotPaint.setColor(MaterialColors.getColor(this,
                com.google.android.material.R.attr.colorOnSecondaryContainer));
        colorsReady = true;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        drawDottedTrack(canvas);
        // Super draws the Material handle and floating label; its track colours
        // are transparent and its stop indicator/ticks are disabled in XML.
        super.onDraw(canvas);
    }

    private void drawDottedTrack(Canvas canvas) {
        int trackWidth = getTrackWidth();
        int height = getHeight();
        if (trackWidth <= 0 || height <= 0) {
            return;
        }
        ensureColors();

        float trackHeight = getTrackHeight();
        float left = getTrackSidePadding();
        float right = left + trackWidth;
        float cy = height / 2f;
        float top = cy - trackHeight / 2f;
        float bottom = cy + trackHeight / 2f;

        float from = getValueFrom();
        float to = getValueTo();
        float fraction = to > from ? (getValue() - from) / (to - from) : 0f;
        fraction = Math.max(0f, Math.min(1f, fraction));
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        float displayed = rtl ? 1f - fraction : fraction;
        float thumbX = left + displayed * trackWidth;

        float gap = Math.max(getThumbTrackGapSize(), 0f);
        // The active portion starts at the layout start edge and ends before
        // the handle gap; the inactive portion continues after the gap.
        float activeStart = rtl ? thumbX + gap : left;
        float activeEnd = rtl ? right : thumbX - gap;
        float inactiveStart = rtl ? left : thumbX + gap;
        float inactiveEnd = rtl ? thumbX - gap : right;

        drawSegment(canvas, inactiveStart, inactiveEnd, top, bottom, left, right, cy,
                rtl, inactiveTrackPaint, inactiveDotPaint);
        drawSegment(canvas, activeStart, activeEnd, top, bottom, left, right, cy,
                rtl, activeTrackPaint, activeDotPaint);
    }

    private void drawSegment(Canvas canvas, float start, float end, float top, float bottom,
            float gridLeft, float gridRight, float cy, boolean rtl,
            Paint trackPaint, Paint dotPaint) {
        if (end <= start) {
            return;
        }
        float radius = Math.min((bottom - top) / 2f, (end - start) / 2f);
        canvas.drawRoundRect(start, top, end, bottom, radius, radius, trackPaint);
        int save = canvas.save();
        segmentPath.reset();
        segmentPath.addRoundRect(start, top, end, bottom, radius, radius, Path.Direction.CW);
        canvas.clipPath(segmentPath);
        drawDots(canvas, gridLeft, gridRight, cy, rtl, dotPaint);
        canvas.restoreToCount(save);
    }

    private void drawDots(Canvas canvas, float left, float right, float cy, boolean rtl,
            Paint paint) {
        float spacing = dotSpacing;
        if (rtl) {
            for (float x = right - spacing / 2f; x > left; x -= spacing) {
                canvas.drawCircle(x, cy, dotRadius, paint);
            }
        } else {
            for (float x = left + spacing / 2f; x < right; x += spacing) {
                canvas.drawCircle(x, cy, dotRadius, paint);
            }
        }
    }
}
