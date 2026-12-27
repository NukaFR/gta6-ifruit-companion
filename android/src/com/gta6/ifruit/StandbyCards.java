package com.gta6.ifruit;

import android.content.Context;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

/** Keep the call buttons stationary when a text arrives, changes or expires. */
public final class StandbyCards extends FrameLayout {
    public StandbyCards(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    private int gap() {
        return Math.round(12 * getResources().getDisplayMetrics().density);
    }

    @Override protected void onMeasure(int widthSpec, int heightSpec) {
        super.onMeasure(widthSpec, heightSpec);
        View notice = findViewById(R.id.noticeCard);
        if (notice.getVisibility() == GONE) return;

        // The weighted frame has its own height independent of the preview.
        // During a call use only the space below the centred buttons.
        View call = findViewById(R.id.callCard);
        int room = getMeasuredHeight();
        if (call.getVisibility() == VISIBLE)
            room = (room - call.getMeasuredHeight()) / 2 - 2 * gap();

        TextView body = findViewById(R.id.noticeBody);
        View name = findViewById(R.id.noticeName);
        Paint.FontMetricsInt font = body.getPaint().getFontMetricsInt();
        int padding = font.ascent - font.top + font.bottom - font.descent;
        int chrome = notice.getPaddingTop() + notice.getPaddingBottom()
                + name.getMeasuredHeight() + ((MarginLayoutParams) body.getLayoutParams()).topMargin;
        int lines = Math.max(1, (room - chrome - padding) / body.getLineHeight());
        if (lines != body.getMaxLines()) {
            body.setMaxLines(lines);
            measureChildWithMargins(notice, widthSpec, 0, heightSpec, 0);
        }
    }

    @Override protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        super.onLayout(changed, left, top, right, bottom);
        View notice = findViewById(R.id.noticeCard);
        View call = findViewById(R.id.callCard);
        if (notice.getVisibility() == GONE || call.getVisibility() != VISIBLE) return;

        int gap = gap();
        int y = call.getBottom() + gap;
        // An invisible card still measures on rotation and font changes.
        // Only its original owner can dismiss or expire it (GONE).
        if (y + notice.getHeight() + gap > getHeight()) {
            notice.setVisibility(INVISIBLE);
        } else {
            notice.offsetTopAndBottom(y - notice.getTop());
            notice.setVisibility(VISIBLE);
        }
    }
}
