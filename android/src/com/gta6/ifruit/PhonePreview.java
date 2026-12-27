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
        final long ticket;
        final int directions;

        Card(long route, Bitmap image, long ticket, int directions) {
            this.ticket = ticket;
            this.directions = directions;
            this.route = route;
            this.image = image;
        }
    }

    private final View hint, steps, previous, next;
    private final ImageView thumb, full;
    private volatile Card card;

    PhonePreview(View root) {
        hint = root.findViewById(R.id.previewHint);
        steps = root.findViewById(R.id.previewSteps);
        previous = root.findViewById(R.id.previewPrevious);
        next = root.findViewById(R.id.previewNext);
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
        // Only the fixed APP15 segment immediately after SOI can enable
        // the two list buttons. Ordinary preview JPEGs remain read-only.
        long ticket = 0;
        int directions = 0;
        if (data.length > 25 && data[11] == (byte)0xff && data[12] == (byte)0xef
                && data[13] == 0 && data[14] == 12 && data[15] == 'I' && data[16] == 'F'
                && data[17] == 'B' && data[18] == 'R' && data[19] == '1'
                && data[24] > 0 && data[24] <= 3) {
            ticket = Integer.toUnsignedLong(ByteBuffer.wrap(data).getInt(20));
            if (ticket != 0) directions = data[24];
        }
        return image == null ? null : new Card(route, image, ticket, directions);
    }

    void receive(Card next, PhoneSession session, long now) {
        clear();
        card = next;
        refresh(session, now);
    }

    boolean visible() { return hint.getVisibility() == View.VISIBLE; }

    Card current() { return card; }

    long route() { return card == null ? 0 : card.route; }

    private static void direction(View button, boolean enabled) {
        button.cancelPendingInputEvents();
        button.setPressed(false);
        button.setEnabled(enabled);
        button.setAlpha(enabled ? 1f : .4f);
    }

    void clear() {
        if (card == null) return;
        card = null;
        direction(previous, false);
        direction(next, false);
        steps.setVisibility(View.GONE);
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
            direction(previous, (card.directions & 1) != 0);
            direction(next, (card.directions & 2) != 0);
            steps.setVisibility(card.directions != 0 ? View.VISIBLE : View.GONE);
        } else if (visible() || session.routePresented()) {
            clear();
        }
    }
}
