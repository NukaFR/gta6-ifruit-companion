package com.gta6.ifruit;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.view.View;
import android.widget.ImageView;

import java.nio.ByteBuffer;

/** A desktop mod can lend the handset a card, never a button or a hit target. */
final class PhonePreview {
    static final class Card {
        final long route;
        final Bitmap image;

        Card(long route, Bitmap image) {
            this.route = route;
            this.image = image;
        }
    }

    private final View hint;
    private final ImageView thumb, full;
    private Card card;

    PhonePreview(View root) {
        hint = root.findViewById(R.id.previewHint);
        thumb = root.findViewById(R.id.previewThumb);
        full = root.findViewById(R.id.previewImage);
    }

    // WsClient already checked the prefix and frame size. Inspect dimensions
    // before allocating a bitmap. A bare prefix withdraws the previous card.
    static Card decode(byte[] data) {
        if (data.length < 13 || data[9] != (byte)0xff || data[10] != (byte)0xd8) return null;
        long route = Integer.toUnsignedLong(ByteBuffer.wrap(data).getInt(5));
        if (route == 0) return null;
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(data, 9, data.length - 9, opts);
        if (opts.outWidth != 360 || opts.outHeight != 216 || !"image/jpeg".equals(opts.outMimeType)) return null;
        opts.inJustDecodeBounds = false;
        Bitmap image = BitmapFactory.decodeByteArray(data, 9, data.length - 9, opts);
        return image == null ? null : new Card(route, image);
    }

    void receive(Card next, PhoneSession session, long now) {
        clear();
        card = next;
        refresh(session, now);
    }

    boolean visible() { return hint.getVisibility() == View.VISIBLE; }

    long route() { return card == null ? 0 : card.route; }

    void clear() {
        if (card == null) return;
        card = null;
        thumb.setImageDrawable(null);
        full.setImageDrawable(null);
        hint.setVisibility(View.GONE);
        full.setVisibility(View.GONE);
    }

    void refresh(PhoneSession session, long now) {
        if (card == null) return;
        if (session.status == null || card.route != session.status.routeId) {
            clear();
        } else if (session.showsPreview(card.route, now)) {
            if (visible()) return;
            thumb.setImageBitmap(card.image);
            full.setImageBitmap(card.image);
            hint.setVisibility(View.VISIBLE);
            full.setVisibility(View.VISIBLE);
        } else if (visible() || session.routePresented()) {
            clear();
        }
    }
}
