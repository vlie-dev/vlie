// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package com.ex.util;

import java.util.Objects;

/** String helpers. */
public final class Strings {
    private Strings() {
    }

    /**
     * Pads {@code text} on the right to {@code width} characters.
     *
     * @param text the text
     * @param width the width
     * @return the padded text
     */
    public static String pad(String text, int width) {
        Objects.requireNonNull(text);
        StringBuilder b = new StringBuilder(text);
        while (b.length() < width) {
            b.append(' ');
        }
        return b.toString();
    }

    public static String pad(String text) {
        return pad(text, 8);
    }

    public static <T> String join(Iterable<T> items, String sep) {
        StringBuilder b = new StringBuilder();
        for (T item : items) {
            if (b.length() > 0) {
                b.append(sep);
            }
            b.append(item);
        }
        return b.toString();
    }

    public interface Visitor<R> {
        R visit(String s);
    }

    public static abstract class Base implements Visitor<Integer> {
        protected abstract int weight();

        @Override
        public Integer visit(String s) {
            return s.length() * weight();
        }
    }

    public static class Heavy extends Base {
        @Override
        protected int weight() {
            return 10;
        }
    }
}
