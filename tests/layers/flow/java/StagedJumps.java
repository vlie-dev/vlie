// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class StagedJumps {
    int jumps(Object value, int n) {
        outer: while (n > 0) {
            try {
                if (value instanceof String text && !text.isEmpty()) {
                    break outer;
                }
                switch (n) {
                    case 1: continue outer;
                    case 2: return 2;
                    default: n--;
                }
            } catch (RuntimeException error) {
                throw error;
            } finally {
                n--;
            }
        }
        return switch (n) {
            case 0 -> 0;
            default -> { yield n; }
        };
    }
}
