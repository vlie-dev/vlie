//! verdict: javac 27.0.1.1 reject h=3f935555a603e64a compiler.err.unreported.exception.need.to.catch.or.throw@8:12
class Service<T> {
    static class Failure extends Exception {}

    void run() throws Failure {}

    void unchecked() {
        run(); //~ J23001 nested-throws-type
    }

    void handled() throws Failure {
        run();
    }
}
