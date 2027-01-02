//! tests: J25027 static-java-base-at-java-9
//! release: 9
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cfa5b45f48273a90
// ===== file: m/module-info.java =====
module m {
    requires static java.base;
}
