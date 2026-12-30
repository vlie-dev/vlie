//! tests: J50002 suppressed-by-foreign-names
//! enable: J50002, J50003
//! xlint: divzero
//! verdict: javac 27.0.1.1 accept h=6840e0062ca98db9 compiler.warn.div.zero@18:20 compiler.warn.div.zero@25:20 compiler.warn.div.zero@42:20 compiler.warn.div.zero@69:20
// ===== file: android/annotation/SuppressLint.java =====
package android.annotation;

public @interface SuppressLint {
    String[] value();
}
// ===== file: UnusedLocalVariable_suppressed_by_foreign_names.java =====
import android.annotation.SuppressLint;

class UnusedLocalVariable_suppressed_by_foreign_names {
    @SuppressWarnings("unused")
    int suppressedByVlieName(int x) {
        int a = 1;
        return x / 0;
        //         ^ J32002
    }

    @SuppressWarnings("UnusedVariable")
    int suppressedByErrorProne(int x) {
        int b = 2;
        return x / 0;
        //         ^ J32002
    }

    @SuppressWarnings("PMD.UnusedLocalVariable")
    int suppressedByPmdRule(int n) {
        int c = 3;
        int x = n;
        x = x + 1;
     // ^ J50003 overwritten-before-read
        x = 2;
        return x;
    }

    @SuppressWarnings("PMD")
    int suppressedByPmdAll(int x) {
        int d = 4;
        return x / 0;
        //         ^ J32002
    }

    @SuppressWarnings("java:S1481")
    int suppressedBySonarJava(int n) {
        int e = 5;
        int x = n;
        x = x + 1;
     // ^ J50003 overwritten-before-read
        x = 2;
        return x;
    }

    @SuppressWarnings("squid:S1481")
    int suppressedBySonarSquid(int n) {
        int f = 6;
        int x = n;
        x = x + 1;
     // ^ J50003 overwritten-before-read
        x = 2;
        return x;
    }

    @SuppressLint("J50002")
    int suppressedByJavaSuppressLint(int x) {
        int s = 7;
        return x / 0;
        //         ^ J32002
    }

    void suppressedByNoInspection() {
        // noinspection unused
        int g = 7;
        int h = 8;
        //  ^ J50002 local-never-read
    }

    @SuppressWarnings("UNUSED")
    void wrongCaseVlie() {
        int i = 9;
        //  ^ J50002 local-never-read
    }

    @SuppressWarnings("unusedvariable")
    void wrongCaseForeign() {
        int j = 10;
        //  ^ J50002 local-never-read
    }

    void outsideScope() {
        int k = 11;
        //  ^ J50002 local-never-read
    }
}
