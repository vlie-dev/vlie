//! xlint: -XDfind=lambda
//! verdict: javac 27.0.1.1 accept h=9217c4504166b8c9 compiler.warn.potential.lambda.found@31:42 compiler.warn.potential.lambda.found@37:41 compiler.warn.potential.lambda.found@43:55 compiler.warn.potential.lambda.found@54:50 compiler.warn.potential.lambda.found@61:59
interface Action {
    int CONST = 1;
    void run();
    default void helper() {}

    static void inInterface() {
        Action directSuperInInterface = new Action() {
            public void run() {
                Action.super.helper();
            }
        };
    }
}

class Base {
    void m() {}
}

class QualifiedSuperAndShadowing extends Base {
    void m() {}

    void cases() {
        Action directInterfaceSuper = new Action() {
            public void run() {
                Action.super.helper();
            }
        };

        Action outerSuper = new Action() { //~ J29005 qualified-super-and-shadowing
            public void run() {
                QualifiedSuperAndShadowing.super.m();
            }
        };

        Action outerThis = new Action() { //~ J29005 qualified-super-and-shadowing
            public void run() {
                QualifiedSuperAndShadowing.this.m();
            }
        };

        Action nestedSubInterfaceSuper = new Action() { //~ J29005 qualified-super-and-shadowing
            public void run() {
                class SubAction implements Action {
                    public void run() {
                        Action.super.helper();
                    }
                }
                new SubAction().run();
            }
        };

        Action shadowedLocalConst = new Action() { //~ J29005 qualified-super-and-shadowing
            public void run() {
                int CONST = 2;
                int x = CONST;
            }
        };

        Action nestedPrivateShadowsDefault = new Action() { //~ J29005 qualified-super-and-shadowing
            public void run() {
                class Local {
                    private void helper() {}
                    void go() {
                        helper();
                    }
                }
                new Local().go();
            }
        };
    }
}
