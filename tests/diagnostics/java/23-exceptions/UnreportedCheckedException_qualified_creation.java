//! tests: J23001 throwing-creation-qualifier
//! verdict: javac 27.0.1.1 reject h=cd36c7316db4feb8 compiler.err.unreported.exception.need.to.catch.or.throw@18:13 compiler.err.unreported.exception.need.to.catch.or.throw@23:13 compiler.err.except.never.thrown.in.try@45:11 compiler.err.unreported.exception.need.to.catch.or.throw@54:13 compiler.err.unreported.exception.need.to.catch.or.throw@63:13 compiler.err.unreported.exception.need.to.catch.or.throw@69:12
// The qualifier of a qualified class creation is evaluated, so what it throws
// counts like any other expression (JLS 11.2.1, 15.9.4).
import java.io.IOException;
import java.sql.SQLException;

class QualifiedCreation {
    class Inner {}

    interface Action<E extends Exception> { void run() throws E; }

    static <E extends Exception> void run(Action<E> action) throws E {}

    static QualifiedCreation make() throws IOException { return new QualifiedCreation(); }

    void uncaught() {
        make().new Inner();
//      ^ J23001 throwing-creation-qualifier
    }

    void uncaughtAnonymous() {
        make().new Inner() {};
//      ^ J23001 throwing-creation-qualifier
    }

    void caught() {
        try {
            make().new Inner();
        } catch (IOException e) {
        }
    }

    void caughtAnonymous() {
        try {
            make().new Inner() {};
        } catch (IOException e) {
        }
    }

    void neverThrown() {
        try {
            make().new Inner();
        } catch (IOException e) {
        } catch (SQLException e) {
//        ^ J23003 throwing-creation-qualifier
        }
    }

    void rethrown() {
        try {
            make().new Inner();
        } catch (Exception e) {
            throw e;
//          ^ J23001 throwing-creation-qualifier
        }
    }

    void rethrownAnonymous() {
        try {
            make().new Inner() {};
        } catch (Exception e) {
            throw e;
//          ^ J23001 throwing-creation-qualifier
        }
    }

    void inferredFromLambda() {
        run(() -> make().new Inner());
//      ^ J23001 throwing-creation-qualifier
    }
}
