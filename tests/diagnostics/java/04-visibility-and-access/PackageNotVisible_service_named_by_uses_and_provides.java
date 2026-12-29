//! tests: J04003 qualified-service-of-module-not-read
//! verdict: javac 27.0.1.1 reject h=be3e3b4f0630ead2 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@12:14 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@14:18 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@16:42
// ===== file: m/impl/MyDriver.java =====
package impl;

public class MyDriver {}
// ===== file: m/module-info.java =====
// Module `m` reads `java.base` alone, so each qualified name of a `java.sql`
// type in a `uses` or `provides` directive names a package it can't see,
// once per directive.
module m {
    uses java.sql.Driver;
    //~^ J04003 qualified-service-of-module-not-read
    provides java.sql.Driver with impl.MyDriver;
    //~^ J04003 qualified-service-of-module-not-read
    provides java.lang.Runnable with java.sql.Timestamp;
    //~^ J04003 qualified-service-of-module-not-read
}
