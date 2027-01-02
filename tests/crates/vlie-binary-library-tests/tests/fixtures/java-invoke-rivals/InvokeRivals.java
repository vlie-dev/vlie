// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compiled with javac -d <classes> InvokeRivals.java.
package lib.invoke;

public class InvokeRivals {
    public static class IntArg {
        public char invoke(int x) { return 'x'; }
    }
    public static class BooleanArg {
        public char invoke(boolean x) { return 'x'; }
    }
    public static class VarargArg {
        public char invoke(int... xs) { return 'x'; }
    }
    public static class ProtectedArg {
        protected char invoke(int x) { return 'x'; }
    }
}
