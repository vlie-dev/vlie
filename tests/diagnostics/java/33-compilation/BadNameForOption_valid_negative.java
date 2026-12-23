//! tests: J33017 valid-module-names
//! source: 25
//! options: --add-modules java.sql,ALL-SYSTEM --limit-modules java.se --add-exports java.base/jdk.internal.misc=ALL-UNNAMED --add-reads java.sql=ALL-UNNAMED
//! expect: none
//! verdict: javac 25.0.5 accept h=67c6104d46c8326a
class ValidNames {
}
