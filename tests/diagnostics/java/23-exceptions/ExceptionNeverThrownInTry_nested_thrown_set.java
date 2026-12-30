//! tests: J23003 nested-try-thrown-set
//! verdict: javac 27.0.1.1 reject h=2700abdd2d8c2e04 compiler.err.except.never.thrown.in.try@28:11
// A nested try throws what its catches and finally throw, and what a catch
// rethrows precisely (JLS 11.2.2), however deeply the try statements nest.
import java.io.IOException;
import java.sql.SQLException;

class NestedThrownSet {
    static class Broken extends Exception {}

    void raiseIo() throws IOException {}

    void raiseSql() throws SQLException {}

    void propagated() {
        try {
            try {
                try {
                    raiseIo();
                } catch (Exception e) {
                    throw e;
                }
            } finally {
                raiseSql();
            }
        } catch (IOException e) {
        } catch (SQLException e) {
        } catch (Broken e) {
//        ^ J23003 nested-try-thrown-set
        }
    }
}
