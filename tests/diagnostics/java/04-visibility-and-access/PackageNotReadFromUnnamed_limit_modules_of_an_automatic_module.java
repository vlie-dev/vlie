//! options: --limit-modules api --add-modules api
//! tests: J04009 platform-module-outside-limit-modules-of-an-automatic-module
//! verdict: javac 27.0.1.1 reject h=ef7b205eb866c903 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@11:12
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
import api.Api;
import java.sql.Connection;
//~^ J04009 platform-module-outside-limit-modules-of-an-automatic-module

class Use {
    Api api;
    Connection connection;
}
