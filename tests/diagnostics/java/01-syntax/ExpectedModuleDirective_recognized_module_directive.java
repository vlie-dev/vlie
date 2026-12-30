//! tests: J01020 recognized-module-directive
//! tests: J01039 valid-module-body
//! module-source-path: none
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a99ee2932e172481
// ===== file: module-info.java =====
module near { requires java.base; }
