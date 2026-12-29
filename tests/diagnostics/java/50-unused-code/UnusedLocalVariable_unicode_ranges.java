//! enable: J50002
//! verdict: javac 27.0.1.1 accept h=59e73faee714359e
// A local after a supplementary character, and one whose name is spelled
// with Unicode escapes, each report at their name.
class UnusedLocalVariable_unicode_ranges {
    void f() {
        String s = "😀"; int late = 1;
        //     ^ J50002 unicode-name-range
        //                  ^ J50002 unicode-name-range
    }

    void g() {
        int \u0061b = 1;
        //  ^ J50002 unicode-name-range
    }
}
