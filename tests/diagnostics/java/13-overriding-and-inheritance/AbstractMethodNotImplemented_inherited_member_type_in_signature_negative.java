//! tests: J13008 inherited-member-type-in-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9d70eb03fa3ba6e8
// ===== file: server/Handler.java =====
package server;

public interface Handler {
    void handle();
}
// ===== file: rules/Rule.java =====
package rules;

public abstract class Rule {
    public abstract Handler matchAndApply(Handler input);

    public static class Handler {
        public Handler(Handler wrapped) {}

        public String name() {
            return "";
        }
    }
}
// ===== file: rules/Use.java =====
package rules;

import server.Handler;

class Use {
    Handler server;

    void m() {
        Rule anonymous = new Rule() {
            @Override
            public Handler matchAndApply(Handler input) {
                String name = input.name();
                return new Handler(input);
            }
        };
        class Local extends Rule {
            @Override
            public Handler matchAndApply(Handler input) {
                return new Handler(input);
            }
        }
    }
}
