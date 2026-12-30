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
                    case 3: break;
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

    void localJumps(boolean flag) {
        block: {
            while (flag) {
                if (flag) break;
                if (!flag) continue;
                break block;
            }
        }
        Runnable action = () -> {
            while (flag) {
                if (!flag) continue;
                break;
            }
            return;
        };
        action.run();
    }

    enum Direction { LEFT, RIGHT }

    int exhaustive(Direction direction) {
        return switch (direction) {
            case LEFT -> -1;
            case RIGHT -> 1;
        };
    }

    int nestedYield(Direction direction, int n) {
        int cleanup = 0;
        int assigned;
        int result = switch (direction) {
            case LEFT -> {
                try {
                    yield switch (n) {
                        case 0 -> {
                            try { yield 1; } finally { cleanup++; }
                        }
                        default -> 2;
                    };
                } finally {
                    assigned = cleanup;
                }
            }
            case RIGHT -> {
                assigned = 4;
                yield 0;
            }
        };
        return result + assigned;
    }
}
