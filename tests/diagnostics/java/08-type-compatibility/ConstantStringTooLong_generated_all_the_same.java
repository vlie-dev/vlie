//! tests: J08040 generated-all-the-same
//! verdict: javac 27.0.1.1 reject h=5e43bf2101806604 compiler.err.limit.string@21:42 compiler.err.limit.string@30:26 compiler.err.limit.string@41:26 compiler.err.limit.string@52:42 compiler.err.limit.string@60:55
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A constant condition excludes only what no run gets to, and a local class
// has a class file of its own wherever it is.
class GeneratedAllTheSame {
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    static class InALocalClass {
        void run(String text) {
            if (text.isEmpty() && false) {
                class Local {
                    String value = BLOCK + BLOCK; //~ J08040 generated-all-the-same
                }
            }
        }
    }

    static class AfterAnAssertion {
        String run(String text) {
            assert false : text;
            return BLOCK + BLOCK; //~ J08040 generated-all-the-same
        }
    }

    static class AfterALoop {
        String run(String text) {
            while (text.isEmpty() || true) {
                if (text.isBlank() && true) {
                    break;
                }
            }
            return BLOCK + BLOCK; //~ J08040 generated-all-the-same
        }
    }

    static class InAFinallyBlock {
        String run(String text) {
            try {
                if (true) {
                    return text;
                }
            } finally {
                System.out.println(BLOCK + BLOCK); //~ J08040 generated-all-the-same
            }
            return text;
        }
    }

    static class InTheOtherBranch {
        String run(String text) {
            return !(text.isEmpty() && false) ? BLOCK + BLOCK : text; //~ J08040 generated-all-the-same
        }
    }
}
