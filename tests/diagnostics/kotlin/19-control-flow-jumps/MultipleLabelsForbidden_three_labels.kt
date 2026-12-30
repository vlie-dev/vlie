//! verdict: kotlinc 2.4.20 reject h=ea6447d9709caf4f MULTIPLE_LABELS_ARE_FORBIDDEN@6:5 MULTIPLE_LABELS_ARE_FORBIDDEN@7:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    a@ //~ K19007 three-labels
    b@ //~ K19007 three-labels
    c@ while (true) {}
}
