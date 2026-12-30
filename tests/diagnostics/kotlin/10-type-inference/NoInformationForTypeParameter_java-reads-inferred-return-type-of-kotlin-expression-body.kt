//! verdict: kotlinc 2.4.20 accept h=efad11d555bab6bb
//! tests: K10003 java-reads-inferred-return-type-of-kotlin-expression-body
//! expect: none
// ===== file: r/Rule.java =====
package r;

public class Rule {
    private String message;

    public Rule(int version, String expr) {
    }

    public void setMessage(String message) {
        this.message = message;
    }

    public String getMessage() {
        return message;
    }

    public void apply(Object target, Object context) {
    }
}
// ===== file: k/BaseHelper.kt =====
package k

import r.Rule

abstract class BaseHelper<Self : BaseHelper<Self, T>, T : CharSequence>(
    protected val name: String,
) {
    @JvmOverloads
    fun newRule(expr: String, version: Int = 1) =
        Rule(version, expr).apply {
            message = this@BaseHelper.name
        }

    fun count(s: String) = s.length

    fun names() = listOf("a", "b")
}

fun twice(x: Int) = x * 2
// ===== file: j/Helper.java =====
package j;

import k.BaseHelper;

public class Helper extends BaseHelper<Helper, String> {
    public static final Helper DEFAULT = new Helper();

    Helper() {
        super("helper");
    }
}
// ===== file: j/Main.java =====
package j;

import java.util.List;
import k.BaseHelperKt;
import r.Rule;

class Main {
    private final Helper helper = Helper.DEFAULT;

    Rule rule() {
        Rule a = helper.newRule("x");
        Rule b = Helper.DEFAULT.newRule("y", 2);
        return a.getMessage().isEmpty() ? b : a;
    }

    void run(Rule rule) {
    }

    int sizes() {
        run(helper.newRule("z"));
        List<String> names = helper.names();
        return helper.count("abc") + names.size() + BaseHelperKt.twice(2);
    }
}
