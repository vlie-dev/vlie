//! release: 25
//! tests: J04002 one-module-in-two-roots
//! expect: none
//! test-modules: :test
//! verdict: javac 25.0.5 accept h=c9830d236635780e
// ===== file: m/module-info.java =====
// MODULE: :main ->
module m { exports pkg.api; }
// ===== file: m/pkg/internal/Internal.java =====
// MODULE: :main ->
package pkg.internal; public class Internal {}
// ===== file: m/pkg/api/Api.java =====
// MODULE: :main ->
package pkg.api; public class Api {}
// ===== file: test/m/module-info.java =====
// MODULE: :test -> :main
module m { }
// ===== file: test/m/pkg/tests/InternalTest.java =====
// MODULE: :test -> :main
package pkg.tests;
import pkg.internal.Internal;
public class InternalTest { Internal i; }
