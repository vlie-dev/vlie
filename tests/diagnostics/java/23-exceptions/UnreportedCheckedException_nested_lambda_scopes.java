//! tests: J23001 lambda-body-outside-function-type-throws
//! verdict: javac 27.0.1.1 reject h=a2dc0191946b10cb compiler.err.unreported.exception.need.to.catch.or.throw@15:43 compiler.err.unreported.exception.need.to.catch.or.throw@22:16
import java.io.IOException;
import java.sql.SQLException;

class NestedLambdaScopes {
    interface AllowsSql { void run() throws SQLException; }

    static void io() throws IOException {}
    static void sql() throws SQLException {}

    void f() throws IOException {
        try {
            AllowsSql outer = () -> {
                Runnable inner = () -> sql(); //~ J23001 lambda-body-outside-function-type-throws
                sql();
            };
            sql();
        } catch (SQLException e) {
            io();
        } finally {
            sql(); //~ J23001 finally-outside-own-catches
        }
        io();
    }
}
