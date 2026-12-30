//! tests: J50001 configured-nested-source
//! enable: J50002
//! verdict: javac 27.0.1.1 accept h=c3bc418acde8e3c2
// ===== file: helpers/Helper.java =====
package helpers;
public class Helper {}
// ===== file: nested/app/User.java =====
package app;
import helpers.Helper;
//~^ J50001
class User {
    void f() {
        int unused = 1;
        //  ^ J50002 local-never-read
    }
}
