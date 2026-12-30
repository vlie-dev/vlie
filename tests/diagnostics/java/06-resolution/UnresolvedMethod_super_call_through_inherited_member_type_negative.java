//! tests: J06005 super-call-through-inherited-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=61f8b58bb5b8a2db
// `Parser` in a member class of `MatchTemplate` names the member type
// `MatchTemplate` inherits from `Template`, which shadows the package's
// `Parser` (JLS 6.4.1, 8.5), so `super.add(...)` reaches its method.
// ===== file: p/Parser.java =====
package p;

final class Parser {
}
// ===== file: p/Template.java =====
package p;

public class Template {
    protected static class Parser {
        protected void add(String segment) {
        }
    }
}
// ===== file: p/MatchTemplate.java =====
package p;

public class MatchTemplate extends Template {
    protected static class MatchParser extends Parser {
        @Override
        protected void add(String segment) {
            super.add(segment);
        }
    }
}
