//! tests: J25016 package-not-exported-to-reader
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1d8cf4e13ce3c117
// ===== file: lib.one/module-info.java =====
module lib.one { }
// ===== file: lib.one/util/Helper.java =====
package util; public class Helper {}
// ===== file: lib.two/module-info.java =====
module lib.two { requires lib.one; }
// ===== file: lib.two/util/Tool.java =====
package util; public class Tool {}
