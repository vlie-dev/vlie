//! tests: J33017 valid-module-names
//! source: 27
//! options: --add-modules java.sql,ALL-SYSTEM --limit-modules java.se --add-exports java.base/jdk.internal.misc=ALL-UNNAMED --add-reads java.sql=ALL-UNNAMED
//! expect: none
//! verdict: javac 27.0.1.1 accept h=172916f63f26515e
class ValidNames {
}
