//! options: --limit-modules api --add-modules api
//! tests: J04009 java-base-not-named-by-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dbdca40db0497192
// An automatic module requires nothing, and `java.base` is within every limit.
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
import api.Api;
import java.util.List;

class Use {
    Api api;
    List<String> names;
}
