//! tests: J04003 service-named-by-its-import-alone
//! verdict: javac 27.0.1.1 reject h=afda982edf32d209 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@6:12
// ===== file: m/module-info.java =====
// The `uses` directive names the service by its simple name, so the import
// alone names the package module `m` can't see.
import java.sql.Driver;
//~^ J04003 service-named-by-its-import-alone

module m {
    uses Driver;
}
