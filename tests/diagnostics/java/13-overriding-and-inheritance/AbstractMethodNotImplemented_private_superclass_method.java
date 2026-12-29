//! verdict: javac 27.0.1.1 reject h=5f415f10742953af compiler.err.does.not.override.abstract@7:12
class Jobs {
    static class Base {
        private void run() { }
    }

    static class Job extends Base implements Runnable { }
//~^ J13008 private-superclass-method-implements-nothing
}
