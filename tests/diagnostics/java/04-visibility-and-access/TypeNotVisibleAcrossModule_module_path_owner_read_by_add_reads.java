//! options: --add-reads app=api --add-modules api
//! tests: J04002 module-path-owner-read-by-add-reads-exports-not-the-package
//! verdict: javac 27.0.1.1 reject h=fe2255fdaa30b1ee compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported,-)@24:8
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {}
// ===== file: modulepath/api/secret/Secret.java =====
package secret;

public class Secret {}
// ===== file: app/module-info.java =====
// app requires nothing; `--add-reads app=api` makes it read api, which
// exports api and not secret.
module app {}
// ===== file: app/app/Use.java =====
package app;

import api.Api;
import secret.Secret;
//~^ J04002 module-path-owner-read-by-add-reads-exports-not-the-package

class Use {
    Api a;
    Secret s;
}
