//! tests: J13008 implementation-types-in-declaring-file
//! expect: none
//! verdict: javac 27.0.1.1 accept h=beece6af8d90ad03
// ===== file: m/Base.java =====
package m;

import java.io.PrintWriter;
import java.sql.Connection;
import java.sql.SQLException;
import java.util.logging.Logger;

import javax.sql.DataSource;

public class Base implements DataSource {
    public Connection getConnection() { return null; }
    public Connection getConnection(String user, String password) { return null; }
    public PrintWriter getLogWriter() { return null; }
    public void setLogWriter(PrintWriter out) {}
    public void setLoginTimeout(int seconds) {}
    public int getLoginTimeout() { return 0; }
    public Logger getParentLogger() { return null; }
    public <T> T unwrap(Class<T> iface) throws SQLException { return null; }
    public boolean isWrapperFor(Class<?> iface) { return false; }
}
// ===== file: p/Plain.java =====
package p;

import m.Base;

class Plain extends Base {}
