//! tests: J25047 descriptor-below-source-path-root
//! expect: none
//! verdict: javac 25.0.5 accept h=c6164ac33571a668
// ===== file: sourcepath/sub/module-info.java =====
module m { }
// ===== file: Main.java =====
public class Main {
}
