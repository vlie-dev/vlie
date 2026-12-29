//! tests: J54001 other-primitive-or-factory
//! expect: none
//! enable: J54001
//! release: 11
//! verdict: javac 27.0.1.1 accept h=6ad9ca20f1b03318
class TemporaryObjectOnStringParse_negative {
    long other(String s) {
        // Another primitive than the wrapper's own is a conversion.
        return Integer.valueOf(s).longValue();
    }

    int number(int i) {
        // The factory takes a primitive, which is no parse.
        return Integer.valueOf(i).intValue();
    }

    String text(String s) {
        return Integer.valueOf(s).toString();
    }

    int direct(String s) {
        return Integer.parseInt(s);
    }

    Integer kept(String s) {
        return Integer.valueOf(s);
    }

    long nested(String s) {
        return Long.valueOf(s).longValue();
    }

    static class Long {
        static Long valueOf(String s) {
            return new Long();
        }

        long longValue() {
            return 0L;
        }
    }
}
