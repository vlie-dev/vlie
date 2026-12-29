//! tests: J01020 recognized-module-directive
//! tests: J01039 valid-module-body
//! module-source-path: none
//! expect: none
//! verdict: javac 25.0.5 accept h=a99ee2932e172481
// ===== file: module-info.java =====
module near { requires java.base; }
