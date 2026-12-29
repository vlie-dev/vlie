//! verdict: javac 27.0.1.1 reject h=df632b7471228ede compiler.err.cant.access(compiler.misc.cant.resolve.modules,-)@0:0 compiler.err.module.name.mismatch@3:1 compiler.err.module.name.mismatch@3:8 compiler.err.not.in.module.on.module.source.path@7:1
// ===== file: main/module-info.java =====
module m { exports pkg.api; }
// ===== file: main/pkg/internal/Internal.java =====
package pkg.internal; public class Internal {}
// ===== file: extra/pkg/tests/InternalTest.java =====
package pkg.tests;
//~^ J25046 file-outside-every-module-directory
import pkg.internal.Internal;
public class InternalTest { Internal i; }
