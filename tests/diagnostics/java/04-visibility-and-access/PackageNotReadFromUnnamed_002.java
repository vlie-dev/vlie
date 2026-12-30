//! options: --limit-modules java.base
//! verdict: javac 27.0.1.1 reject h=6bab4ee98f024af1 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@3:12 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@5:12 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@10:22
import java.sql.Connection;
//~^ J04009 platform-module-not-read
import java.sql.*;
//~^ J04009 platform-module-not-read

class PackageNotReadFromUnnamed_002 {
    Connection c;
    Class<?> k = java.sql.Connection.class;
    //~^ J04009 platform-module-not-read
}
