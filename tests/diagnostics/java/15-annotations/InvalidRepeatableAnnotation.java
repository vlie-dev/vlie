//! verdict: javac 25.0.5 reject h=5939e53b8bdbd154 compiler.err.duplicate.annotation.missing.container@3:6
@interface Tag {}
@Tag @Tag class C {}
  // ^^^^ J15006 repeat-on-type
