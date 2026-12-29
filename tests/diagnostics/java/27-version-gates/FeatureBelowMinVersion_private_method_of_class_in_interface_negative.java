//! tests: J27014 private-method-of-class-in-interface
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=ffaa5c1872e9ac4d compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
// A private method of an anonymous class, an enum constant's body or a
// member class declared in an interface belongs to that class, not to the
// interface, so it needs no release that allows private interface methods.
interface Reporter {
    void report(String message);

    static Reporter toLogger() {
        return new Reporter() {
            private String prefix() {
                return "at ";
            }

            @Override
            public void report(String message) {
                System.out.println(prefix() + message);
            }
        };
    }

    enum Level {
        WARN {
            private String tag() {
                return "w";
            }
        };
    }

    class Helper {
        private void help() {}
    }
}
