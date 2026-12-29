//! enable: J50002
//! verdict: javac 27.0.1.1 reject h=2a2f820e3193aa81 compiler.err.illegal.start.of.expr@8:17
// A body with a parse error reports no unread local, because recovery can
// drop the read that uses it, while a clean sibling body still reports one.
class UnusedLocalVariable_parse_error_sibling {
    void broken() {
        int unread = 1;
        int x = ;
        //      ^ J01008 empty-initializer
    }

    void clean() {
        int unused = 2;
        //  ^ J50002 clean-sibling-body
    }
}
