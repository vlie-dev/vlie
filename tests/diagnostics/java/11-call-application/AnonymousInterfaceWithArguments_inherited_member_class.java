//! tests: J11010 inherited-member-class
//! verdict: javac 27.0.1.1 reject h=40a9ac278efc6dca compiler.err.anon.class.impl.intf.no.args@33:59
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
    void m() {
        Rule anonymous = new Rule() {
            @Override
            public Handler matchAndApply(Handler input) {
                server.Handler named = new server.Handler(input) {
//                                                        ^ J11010 inherited-member-class
                    @Override
                    public void handle() {}
                };
                return new Handler(input) {
                    @Override
                    public String name() {
                        return "wrapped";
                    }
                };
            }
        };
    }
}
