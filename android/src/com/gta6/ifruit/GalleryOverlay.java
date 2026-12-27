// SPDX-License-Identifier: GPL-3.0-or-later
package com.gta6.ifruit;

import android.app.Activity;
import android.content.ContentValues;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.MediaStore;
import android.util.LruCache;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.ScaleGestureDetector;
import android.view.View;
import android.view.ViewGroup;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.GridView;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Full-screen Snapmatic photo gallery overlay with bounded cache, lightbox, save, and wallpaper actions. */
final class GalleryOverlay {
    interface Callbacks {
        void onWallpaperChanged(Bitmap bitmap, String name);
    }

    private static final String WALLPAPER_FILE = "standby_wallpaper.jpg";
    private final Activity activity;
    private final Callbacks callbacks;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ExecutorService loader = Executors.newFixedThreadPool(2);
    private final LruCache<String, Bitmap> thumbCache;
    private final List<CompanionClient.PhotoItem> items = new ArrayList<>();

    private FrameLayout root;
    private FrameLayout viewer;
    private ImageView fullImage;
    private TextView statusLabel;
    private TextView viewerTitle;
    private BaseAdapter adapter;
    private CompanionClient client;
    private int currentIndex = -1;
    private float zoom = 1f;
    private float swipeStartX;
    private long lastTapMs;
    private ScaleGestureDetector scaleDetector;
    private boolean open;

    GalleryOverlay(Activity activity, Callbacks callbacks) {
        this.activity = activity;
        this.callbacks = callbacks;
        int cacheKb = Math.max(2048, (int) (Runtime.getRuntime().maxMemory() / 1024L / 16L));
        this.thumbCache = new LruCache<String, Bitmap>(cacheKb) {
            @Override protected int sizeOf(String key, Bitmap value) {
                return value.getByteCount() / 1024;
            }
        };
    }

    static Bitmap loadCachedWallpaper(Activity activity) {
        File file = new File(activity.getFilesDir(), WALLPAPER_FILE);
        if (!file.isFile()) return null;
        return BitmapFactory.decodeFile(file.getAbsolutePath());
    }

    static void clearCachedWallpaper(Activity activity) {
        File file = new File(activity.getFilesDir(), WALLPAPER_FILE);
        if (file.exists()) file.delete();
        Config.setWallpaperPhoto(activity, "");
    }

    boolean isOpen() { return open; }

    void close() {
        if (viewer != null) viewer.setVisibility(View.GONE);
        if (root != null) root.setVisibility(View.GONE);
        open = false;
    }

    void destroy() {
        loader.shutdownNow();
        thumbCache.evictAll();
    }

    private void ensureViews() {
        if (root != null) return;
        float d = activity.getResources().getDisplayMetrics().density;
        int pad = Math.round(12 * d);

        root = new FrameLayout(activity);
        root.setBackgroundColor(0xF5070711);
        root.setClickable(true);
        root.setVisibility(View.GONE);

        LinearLayout listCol = new LinearLayout(activity);
        listCol.setOrientation(LinearLayout.VERTICAL);
        listCol.setPadding(pad, pad, pad, pad);

        LinearLayout header = new LinearLayout(activity);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        TextView title = new TextView(activity);
        title.setText("Snapmatic Gallery");
        title.setTextColor(Color.WHITE);
        title.setTextSize(19);
        header.addView(title, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        statusLabel = new TextView(activity);
        statusLabel.setTextColor(0xFFBAB8CE);
        statusLabel.setTextSize(13);
        header.addView(statusLabel);
        Button closeBtn = new Button(activity);
        closeBtn.setText("×");
        closeBtn.setTextColor(Color.WHITE);
        closeBtn.setTextSize(22);
        closeBtn.setBackgroundColor(Color.TRANSPARENT);
        closeBtn.setOnClickListener(v -> close());
        header.addView(closeBtn, new LinearLayout.LayoutParams(Math.round(48 * d), Math.round(48 * d)));
        listCol.addView(header);

        GridView grid = new GridView(activity);
        grid.setNumColumns(3);
        grid.setHorizontalSpacing(Math.round(6 * d));
        grid.setVerticalSpacing(Math.round(6 * d));
        adapter = new BaseAdapter() {
            @Override public int getCount() { return items.size(); }
            @Override public Object getItem(int position) { return items.get(position); }
            @Override public long getItemId(int position) { return position; }
            @Override public View getView(int position, View convertView, ViewGroup parent) {
                ImageView iv = (convertView instanceof ImageView) ? (ImageView) convertView : new ImageView(activity);
                int size = Math.max(Math.round(96 * d), parent.getWidth() / 3 - Math.round(6 * d));
                iv.setLayoutParams(new GridView.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, size));
                iv.setScaleType(ImageView.ScaleType.CENTER_CROP);
                iv.setBackgroundColor(0xFF1C1A2C);
                CompanionClient.PhotoItem item = items.get(position);
                iv.setTag(item.name);
                Bitmap cached = thumbCache.get(item.name);
                iv.setImageBitmap(cached);
                if (cached == null && client != null) {
                    CompanionClient activeClient = client;
                    loader.execute(() -> {
                        try {
                            byte[] data = activeClient.galleryPhoto(item.name);
                            Bitmap bm = decodeSampled(data, 360);
                            if (bm == null) return;
                            thumbCache.put(item.name, bm);
                            main.post(() -> {
                                if (item.name.equals(iv.getTag())) iv.setImageBitmap(bm);
                            });
                        } catch (Exception ignored) {}
                    });
                }
                return iv;
            }
        };
        grid.setAdapter(adapter);
        grid.setOnItemClickListener((p, v, pos, id) -> showViewer(pos));
        listCol.addView(grid, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        root.addView(listCol, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // Fullscreen photo viewer overlay
        viewer = new FrameLayout(activity);
        viewer.setBackgroundColor(0xFA05050C);
        viewer.setClickable(true);
        viewer.setVisibility(View.GONE);

        LinearLayout vCol = new LinearLayout(activity);
        vCol.setOrientation(LinearLayout.VERTICAL);
        vCol.setPadding(pad, pad, pad, pad);

        LinearLayout vHead = new LinearLayout(activity);
        vHead.setOrientation(LinearLayout.HORIZONTAL);
        vHead.setGravity(Gravity.CENTER_VERTICAL);
        viewerTitle = new TextView(activity);
        viewerTitle.setTextColor(Color.WHITE);
        viewerTitle.setTextSize(15);
        vHead.addView(viewerTitle, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        Button vClose = new Button(activity);
        vClose.setText("×");
        vClose.setTextColor(Color.WHITE);
        vClose.setTextSize(22);
        vClose.setBackgroundColor(Color.TRANSPARENT);
        vClose.setOnClickListener(v -> viewer.setVisibility(View.GONE));
        vHead.addView(vClose, new LinearLayout.LayoutParams(Math.round(48 * d), Math.round(48 * d)));
        vCol.addView(vHead);

        fullImage = new ImageView(activity);
        fullImage.setScaleType(ImageView.ScaleType.FIT_CENTER);
        scaleDetector = new ScaleGestureDetector(activity, new ScaleGestureDetector.SimpleOnScaleGestureListener() {
            @Override public boolean onScale(ScaleGestureDetector detector) {
                setZoom(zoom * detector.getScaleFactor());
                return true;
            }
        });
        fullImage.setOnTouchListener((v, ev) -> {
            scaleDetector.onTouchEvent(ev);
            if (scaleDetector.isInProgress()) return true;
            if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
                long t = System.currentTimeMillis();
                if (t - lastTapMs < 280) {
                    setZoom(zoom > 1.05f ? 1f : 2.2f);
                    lastTapMs = 0;
                    return true;
                }
                lastTapMs = t;
                swipeStartX = ev.getX();
            } else if (ev.getActionMasked() == MotionEvent.ACTION_UP && zoom <= 1.05f) {
                float dx = ev.getX() - swipeStartX;
                if (Math.abs(dx) > 64 * d) {
                    showViewer(currentIndex + (dx < 0 ? 1 : -1));
                }
            }
            return true;
        });
        vCol.addView(fullImage, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        LinearLayout navRow = new LinearLayout(activity);
        navRow.setOrientation(LinearLayout.HORIZONTAL);
        Button prev = actionButton("Prev", v -> showViewer(currentIndex - 1));
        Button next = actionButton("Next", v -> showViewer(currentIndex + 1));
        Button save = actionButton("Save", v -> saveCurrentPhoto());
        navRow.addView(prev, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        navRow.addView(next, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        navRow.addView(save, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        vCol.addView(navRow);

        LinearLayout wallRow = new LinearLayout(activity);
        wallRow.setOrientation(LinearLayout.HORIZONTAL);
        Button setWall = actionButton("Set Wallpaper", v -> setCurrentWallpaper());
        Button resetWall = actionButton("Reset Wallpaper", v -> {
            clearCachedWallpaper(activity);
            callbacks.onWallpaperChanged(null, "");
            Toast.makeText(activity, "Wallpaper reset", Toast.LENGTH_SHORT).show();
        });
        wallRow.addView(setWall, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        wallRow.addView(resetWall, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        vCol.addView(wallRow);

        viewer.addView(vCol, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        root.addView(viewer, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        ViewGroup decor = activity.findViewById(android.R.id.content);
        decor.addView(root, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    private Button actionButton(String label, View.OnClickListener click) {
        Button b = new Button(activity);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(Color.WHITE);
        b.setOnClickListener(click);
        return b;
    }

    private void setZoom(float next) {
        zoom = Math.max(1f, Math.min(3.5f, next));
        fullImage.setScaleX(zoom);
        fullImage.setScaleY(zoom);
    }

    void open(CompanionClient activeClient) {
        if (activeClient == null) return;
        ensureViews();
        client = activeClient;
        open = true;
        viewer.setVisibility(View.GONE);
        root.setVisibility(View.VISIBLE);
        statusLabel.setText("Loading…");
        loader.execute(() -> {
            try {
                List<CompanionClient.PhotoItem> list = activeClient.gallery();
                main.post(() -> {
                    if (!open) return;
                    items.clear();
                    items.addAll(list);
                    adapter.notifyDataSetChanged();
                    statusLabel.setText(list.isEmpty() ? "No photos yet" : list.size() + " photos");
                });
            } catch (Exception e) {
                main.post(() -> {
                    if (open) statusLabel.setText("Gallery unavailable");
                });
            }
        });
    }

    private void showViewer(int index) {
        if (items.isEmpty() || client == null) return;
        currentIndex = (index + items.size()) % items.size();
        CompanionClient.PhotoItem item = items.get(currentIndex);
        viewerTitle.setText(item.name);
        setZoom(1f);
        fullImage.setImageBitmap(thumbCache.get(item.name));
        viewer.setVisibility(View.VISIBLE);
        CompanionClient activeClient = client;
        loader.execute(() -> {
            try {
                byte[] data = activeClient.galleryPhoto(item.name);
                Bitmap bm = decodeSampled(data, 1600);
                if (bm == null) return;
                main.post(() -> {
                    if (open && currentIndex >= 0 && currentIndex < items.size()
                            && items.get(currentIndex).name.equals(item.name)) {
                        fullImage.setImageBitmap(bm);
                    }
                });
            } catch (Exception ignored) {}
        });
    }

    private void saveCurrentPhoto() {
        if (currentIndex < 0 || currentIndex >= items.size() || client == null) return;
        CompanionClient.PhotoItem item = items.get(currentIndex);
        CompanionClient activeClient = client;
        loader.execute(() -> {
            try {
                byte[] data = activeClient.galleryPhoto(item.name);
                ContentValues cv = new ContentValues();
                cv.put(MediaStore.Images.Media.DISPLAY_NAME, "iFruit_" + item.name + ".jpg");
                cv.put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg");
                if (Build.VERSION.SDK_INT >= 29) {
                    cv.put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/iFruit");
                }
                Uri uri = activity.getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, cv);
                if (uri == null) throw new IllegalStateException("MediaStore insert failed");
                try (OutputStream out = activity.getContentResolver().openOutputStream(uri)) {
                    if (out == null) throw new IllegalStateException("No output stream");
                    out.write(data);
                }
                main.post(() -> Toast.makeText(activity, "Saved to Pictures/iFruit", Toast.LENGTH_SHORT).show());
            } catch (Exception e) {
                main.post(() -> Toast.makeText(activity, "Could not save photo", Toast.LENGTH_SHORT).show());
            }
        });
    }

    private void setCurrentWallpaper() {
        if (currentIndex < 0 || currentIndex >= items.size() || client == null) return;
        CompanionClient.PhotoItem item = items.get(currentIndex);
        CompanionClient activeClient = client;
        loader.execute(() -> {
            try {
                byte[] data = activeClient.galleryPhoto(item.name);
                File dst = new File(activity.getFilesDir(), WALLPAPER_FILE);
                try (FileOutputStream out = new FileOutputStream(dst)) {
                    out.write(data);
                }
                Bitmap bm = decodeSampled(data, 1600);
                Config.setWallpaperPhoto(activity, item.name);
                main.post(() -> {
                    callbacks.onWallpaperChanged(bm, item.name);
                    Toast.makeText(activity, "Standby wallpaper updated", Toast.LENGTH_SHORT).show();
                });
            } catch (Exception e) {
                main.post(() -> Toast.makeText(activity, "Could not set wallpaper", Toast.LENGTH_SHORT).show());
            }
        });
    }

    private static Bitmap decodeSampled(byte[] data, int maxEdge) {
        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(data, 0, data.length, bounds);
        int sample = 1;
        while (bounds.outWidth / sample > maxEdge || bounds.outHeight / sample > maxEdge) {
            sample *= 2;
        }
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        return BitmapFactory.decodeByteArray(data, 0, data.length, opts);
    }
}
