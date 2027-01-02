//! tests: J25011 classpath-only-module
//! verdict: javac 27.0.1.1 reject h=3ba7b00fcdd7de9d compiler.err.import.module.not.found@11:1
// ===== file: classpath/lib/module-info.java =====
module lib {
    exports lib.api;
}
// ===== file: classpath/lib/lib/api/Api.java =====
package lib.api;
public class Api {}
// ===== file: Use.java =====
import module lib;
//~^ J25011 classpath-only-module
import lib.api.Api;
class Use { Api value; }
