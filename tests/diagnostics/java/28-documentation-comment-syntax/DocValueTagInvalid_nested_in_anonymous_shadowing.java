//! tests: J28026 nested-in-anonymous-shadowing
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=07f0b0a556d40ff0 compiler.err.dc.value.not.a.constant@19:17 compiler.err.dc.value.not.a.constant@26:17 compiler.err.dc.value.not.a.constant@34:13 compiler.err.dc.value.not.a.constant@44:21
public class DocValueTagInvalid_nested_in_anonymous_shadowing {
    public static class Base {
        public static int A = 2;
        public static final int B = 99;
    }

    static final int OUTER_CONST = 1;
    static int OUTER_VAR = 3;

    public Object anon = new Object() {
        static final int A = 1;
        static int B = 2;

        class NestedDeclares {
            static int A = 3;
            /** {@value #A} */ //~ J28026
            int x;
        }

        class NestedInherits extends Base {
            /** {@value #A} */
            int okFromEnclosingAnon;
            /** {@value #B} */ //~ J28026
            int badFromEnclosingAnon;
        }
    };

    public Object anonSuperVsOuter = new Base() {
        /** {@value #OUTER_CONST} */
        int okFromOuter;
        /** {@value #OUTER_VAR} */ //~ J28026
        int badFromOuter;
    };

    public enum E {
        ITEM {
            static final int A = 1;

            class NestedInEnum {
                static int A = 2;
                /** {@value #A} */ //~ J28026
                int x;
            }
        };
    }
}
