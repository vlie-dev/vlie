//! options: --add-exports mod.a/internal=mod.b
//! tests: J04002 package-exported-by-add-exports-to-a-named-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c004380cc62de770
// ===== file: mod.a/module-info.java =====
module mod.a { }
// ===== file: mod.a/internal/Secret.java =====
package internal;

public class Secret {}
// ===== file: mod.b/module-info.java =====
module mod.b { requires mod.a; }
// ===== file: mod.b/use/Use.java =====
package use;

import internal.Secret;

public class Use {
    Secret secret;
}
