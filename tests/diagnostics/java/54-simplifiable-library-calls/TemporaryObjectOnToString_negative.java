//! tests: J54002 boxed-or-string-argument
//! expect: none
//! enable: J54002
//! release: 11
//! verdict: javac 27.0.1.1 accept h=6b7bda79e1257d8f
class TemporaryObjectOnToString_negative {
    String parsed(String s) {
        // A string is parsed, which J54001 reports.
        return Integer.valueOf(s).toString();
    }

    String unboxedOnly(Integer boxed) {
        // The value is already boxed.
        return Integer.valueOf(boxed).toString();
    }

    String direct(int i) {
        return Integer.toString(i);
    }

    int hash(int i) {
        return Integer.valueOf(i).hashCode();
    }

    int nullCompare(int a) {
        return Integer.valueOf(a).compareTo(null);
    }

    int staticCompare(int a, int b) {
        return Integer.compare(a, b);
    }

    String shadowed(int i) {
        return Long.valueOf(i).toString();
    }

    static class Long {
        static Long valueOf(int i) {
            return new Long();
        }

        @Override
        public String toString() {
            return "";
        }
    }
}
