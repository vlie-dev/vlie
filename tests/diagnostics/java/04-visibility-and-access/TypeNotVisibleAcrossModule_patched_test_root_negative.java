//! release: 25
//! tests: J04002 one-module-in-two-roots
//! expect: none
//! verdict: javac 25.0.5 reject h=254ea81c913f1749 compiler.err.cant.access(compiler.misc.cant.resolve.modules,-)@0:0 compiler.err.module.name.mismatch@6:1 compiler.err.module.name.mismatch@6:8 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.does.not.read,-)@8:30 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.does.not.read,-)@10:25 compiler.err.duplicate.module@12:1 compiler.err.module.name.mismatch@12:8 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@15:11
// ===== file: main/module-info.java =====
module m { exports pkg.api; }
// ===== file: main/pkg/internal/Internal.java =====
package pkg.internal; public class Internal {}
// ===== file: main/pkg/api/Api.java =====
package pkg.api; public class Api {}
// ===== file: test/module-info.java =====
module m { }
// ===== file: test/pkg/tests/InternalTest.java =====
package pkg.tests;
import pkg.internal.Internal;
public class InternalTest { Internal i; }
