// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p;

public class Clock {
    @Deprecated
    public static int oldNow() { return 1; }
    public static int now() { return 1; }
    int use() { return Clock.oldNow(); }

    public static class Other {
        public static int oldNow() { return 2; }
        int use() { return oldNow(); }
    }
}
