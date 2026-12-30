//! verdict: javac 27.0.1.1 reject h=54cfefd2f7360e8c compiler.err.not.in.module.on.module.source.path@9:1
// ===== file: m/module-info.java =====
module m { exports pkg.api; }
// ===== file: m/pkg/api/Api.java =====
package pkg.api; public class Api {}
// ===== file: m/pkg/internal/Internal.java =====
package pkg.internal; public class Internal {}
// ===== file: extra/pkg/tests/InternalTest.java =====
package pkg.tests;
//~^ J25046 file-outside-every-module-directory
import pkg.internal.Internal;
public class InternalTest { Internal i; }
