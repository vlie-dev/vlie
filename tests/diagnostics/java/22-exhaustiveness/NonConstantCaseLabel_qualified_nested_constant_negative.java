//! tests: J22017 qualified-nested-constant
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fb384eeaa9a0dfc5
// `TypeName.Identifier` names a constant variable when the type name is
// itself qualified (JLS 6.5.5.2, 15.29): a constant of an enum and of a
// class nested in a member interface, named through that interface, is a
// constant case label like one of the interface itself.
class Origin {
    static int parse(String pattern) {
        switch (pattern.charAt(0)) {
            case Renderer.ForMethodName.SYMBOL:
                return 1;
            case Renderer.Plain.SYMBOL:
                return 2;
            case Renderer.KEY:
                return 3;
            case Origin.Renderer.Plain.OTHER:
                return 4;
            default:
                return 0;
        }
    }

    interface Renderer {
        char KEY = 'k';

        enum ForMethodName implements Renderer {
            INSTANCE;

            public static final char SYMBOL = 'm';
        }

        class Plain {
            public static final char SYMBOL = 'p';

            static final char OTHER = 'o';
        }
    }
}
