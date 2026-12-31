//! verdict: javac 27.0.1.1 reject h=ca89357e13cb60d2 compiler.err.var.might.not.have.been.initialized@10:16 compiler.err.cannot.assign.not.declared.guard@17:37 compiler.err.try.with.resources.expr.effectively.final.var@26:14 compiler.err.cannot.assign.not.declared.guard@32:38 compiler.err.cannot.assign.not.declared.guard@42:37 compiler.err.try.with.resources.expr.effectively.final.var@64:22 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@72:17
// Definite assignment for switch statements without default, switch guard
// assignments inside lambdas, and try-with-resources finality.
class SwitchStatementNoMatch {
    int switchNoMatch(int i) {
        int x;
        switch (i) {
            case 1: x = 1; break;
        }
        return x; //~ J21001
    }

    void guardInLambda(Object o) {
        int y = 0;
        Runnable r = () -> {
            switch (o) {
                case String s when (y = 1) > 0 -> {} //~ J21008
                default -> {}
            }
        };
    }

    void tryResources(AutoCloseable ok, AutoCloseable bad) throws Exception {
        try (ok) {}
        bad = null;
        try (bad) {} //~ J21010
    }

    void nestedGuard(Object o, Object inner) {
        switch (o) {
            case String s when switch (inner) {
                case Integer n when (s = "x") != null -> true; //~ J21008
                default -> false;
            } -> {}
            default -> {}
        }
    }

    void nestedGuardOuterGuardVar(Object o, Object p) {
        switch (o) {
            case Object x when (x instanceof String s) && (switch (p) {
                case Object y when (s = "a") != null -> true; //~ J21008
                default -> false;
            }) -> {}
            default -> {}
        }
    }

    void sameGuardVarOk(Object o) {
        switch (o) {
            case Object x when (x instanceof String s) && (s = "a") != null -> {}
            default -> {}
        }
    }

    interface Action {
        void run() throws Exception;
    }

    void capturedTryResourceOuterReassigned(AutoCloseable r) {
        r = null;
        Action a = new Action() {
            public void run() throws Exception {
                try (r) {} //~ J21010
            }
        };
    }

    void capturedTryResourceInnerClassOnly(AutoCloseable r) {
        Action writer = new Action() {
            public void run() {
                r = null; //~ J21007
            }
        };
        Action reader = new Action() {
            public void run() throws Exception {
                try (r) {}
            }
        };
    }
}
