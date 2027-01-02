//! options: --limit-modules java.base --add-modules java.sql
//! tests: J04009 module-required-by-added-module-outside-limit-modules
//! verdict: javac 27.0.1.1 reject h=968c56203cacbca9 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@7:17
// `--add-modules java.sql` resolves `java.sql` and not what it requires, which
// the limit hides.
import java.sql.Connection;
import java.util.logging.Logger;
//~^ J04009 module-required-by-added-module-outside-limit-modules

class PackageNotReadFromUnnamed_required_by_added_outside_limit_modules {
    Connection connection;
    Logger logger;
}
