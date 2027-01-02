//! options: --limit-modules java.sql
//! tests: J04009 platform-module-within-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2c1cf03ec769e8eb
import java.sql.Connection;
import java.util.logging.Logger;

class PackageNotReadFromUnnamed_within_limit_modules_negative {
    Connection connection;
    Logger logger;
}
