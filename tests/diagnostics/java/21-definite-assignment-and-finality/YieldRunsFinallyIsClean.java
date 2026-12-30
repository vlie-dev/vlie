//! expect: none
//! verdict: javac 27.0.1.1 accept h=245513ae94c9e250
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class YieldRunsFinallyIsClean {
    int assignedByFinally(int n) {
        final int value;
        int result = switch (n) {
            default -> {
                try {
                    yield 1;
                } finally {
                    value = 2;
                }
            }
        };
        return result + value;
    }

    int nestedFinally(int n) {
        final int first;
        final int second;
        int result = switch (n) {
            default -> {
                try {
                    try {
                        yield 1;
                    } finally {
                        first = 2;
                    }
                } finally {
                    second = 3;
                }
            }
        };
        return result + first + second;
    }

    enum Direction { LEFT, RIGHT }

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
