package com.gta6.ifruit;

import android.app.Activity;
import android.content.Intent;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.os.*;
import android.view.*;
import android.widget.*;

/** Private, transient game call. No access to the paired host or the rest of the UI. */
public final class IncomingCallActivity extends Activity {
    private String ticket;
    private TextView name;
    private ImageView portrait;
    private LinearLayout actions;
    private Bitmap last;
    private final Handler ui = new Handler(Looper.getMainLooper());
    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        bind(getIntent());
    }
    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        bind(intent);
    }
    private void bind(Intent intent) {
        ticket = intent.getData() == null ? null : intent.getData().getLastPathSegment();
        HandsetService call = HandsetService.incoming(ticket);
        if (call == null) {
            finish();
            return;
        }
        setShowWhenLocked(true);
        setTurnScreenOn(true);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setGravity(Gravity.CENTER);
        root.setPadding(dp(18), dp(30), dp(18), dp(30));
        root.setBackground(new GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM,
                new int[] {0xff312d55, 0xff101222, 0xff080a12}));
        text(root, "iFruit  ·  Incoming game call", 16, 0xffd0c8ff);
        int size = Math.min(dp(150), getResources().getDisplayMetrics().heightPixels / 5);
        portrait = new ImageView(this);
        portrait.setScaleType(ImageView.ScaleType.CENTER_CROP);
        portrait.setClipToOutline(true);
        portrait.setBackground(oval(0xff4a4278));
        portrait.setImageResource(R.drawable.ic_handset);
        last = null;
        LinearLayout.LayoutParams image = new LinearLayout.LayoutParams(size, size);
        image.setMargins(0, dp(25), 0, dp(14));
        root.addView(portrait, image);
        name = text(root, call.displayName(), 32, Color.WHITE);
        name.setMaxLines(2);
        name.setEllipsize(android.text.TextUtils.TruncateAt.END);
        name.setTypeface(Typeface.DEFAULT_BOLD);
        text(root, call.actionable() ? "iFruit Companion" : "Answer in the game", 16, 0xffc7c6dc);
        actions = new LinearLayout(this);
        // Center horizontally only. Vertical centering adds the child's
        // top margin twice and clips the bottom of the button row.
        actions.setGravity(Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        root.addView(actions);
        if (call.actionable()) {
            action("Decline", "DECLINE", 0xffb22b40);
            action("Answer", "ANSWER", 0xff087350);
        } else {
            action("Silence", "SILENCE", 0xff534888);
        }
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.addView(root);
        setContentView(scroll);
    }
    private TextView text(LinearLayout parent, String label, int sp, int color) {
        TextView view = new TextView(this);
        view.setGravity(Gravity.CENTER);
        view.setTextColor(color);
        view.setTextSize(sp);
        view.setText(label);
        parent.addView(view);
        return view;
    }
    private GradientDrawable oval(int color) {
        GradientDrawable d = new GradientDrawable();
        d.setShape(GradientDrawable.OVAL);
        d.setColor(color);
        return d;
    }
    private void action(String label, String command, int color) {
        String bound = ticket;
        Button button = new Button(this);
        button.setText(label);
        button.setAllCaps(false);
        button.setTextSize(17);
        button.setTextColor(Color.WHITE);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(dp(32));
        button.setBackground(shape);
        button.setFilterTouchesWhenObscured(true);
        button.setOnClickListener(v -> {
            HandsetService call = HandsetService.incoming(bound);
            if (call != null) call.respond(bound, command);
            finish();
        });
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(dp(128), dp(60));
        params.setMargins(dp(6), dp(32), dp(6), 0);
        actions.addView(button, params);
    }
    // Match changing caller details and release the lock-screen window on
    // disconnect, expiry, answer, replacement or service shutdown.
    private final Runnable refresh = new Runnable() {
        public void run() {
            HandsetService call = HandsetService.incoming(ticket);
            if (call == null || name == null) {
                finish();
                return;
            }
            if (!name.getText().equals(call.displayName())) name.setText(call.displayName());
            Bitmap next = call.displayPhoto();
            if (next != last) {
                last = next;
                if (next == null) portrait.setImageResource(R.drawable.ic_handset);
                else portrait.setImageBitmap(next);
            }
            ui.postDelayed(this, 120);
        }
    };
    @Override protected void onStart() {
        super.onStart();
        if (!isFinishing()) refresh.run();
    }
    @Override protected void onStop() {
        ui.removeCallbacks(refresh);
        super.onStop();
    }
}
