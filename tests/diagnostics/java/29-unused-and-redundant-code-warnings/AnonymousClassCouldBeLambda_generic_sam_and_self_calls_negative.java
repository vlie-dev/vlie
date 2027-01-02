//! tests: J29005 generic-sam-and-self-calls
//! expect: none
//! xlint: -XDfind=lambda
//! verdict: javac 27.0.1.1 accept h=29c5189033e89757
class NonConvertibleLambdas {
    interface GenericSam {
        <T> void accept(T value);
    }

    interface ParentSam {
        void accept(String value);
    }

    interface DefaultEliminatedGenericSam extends ParentSam {
        default void accept(String value) {}
        <T> void accept(T value);
    }

    interface Action {
        void run();
        default void helper() {}
    }

    GenericSam erasedGeneric = new GenericSam() {
        public void accept(Object value) {}
    };

    DefaultEliminatedGenericSam genericAfterDefault = new DefaultEliminatedGenericSam() {
        public void accept(Object value) {}
    };

    Action recursive = new Action() {
        public void run() {
            if (false) run();
        }
    };

    Action inheritedDefault = new Action() {
        public void run() {
            helper();
        }
    };

    Action nestedLocalCallsOuterAnonymousDefault = new Action() {
        public void run() {
            class Local {
                void invoke() {
                    helper();
                }
            }
            new Local().invoke();
        }
    };

    static void staticContextProtectedObjectCall() {
        Action callsProtectedClone = new Action() {
            public void run() {
                try {
                    clone();
                } catch (CloneNotSupportedException ignored) {
                }
            }
        };
    }
}
