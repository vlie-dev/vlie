//! tests: J50001 line-markers
//! tests: J50002 line-markers
//! enable: J50002, J54003
//! xlint: divzero
//! verdict: javac 27.0.1.1 reject h=0ddd91f8b4390d1a compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@30:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@32:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@34:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@36:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@38:19 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@41:25 compiler.warn.div.zero@68:20 compiler.warn.div.zero@73:20 compiler.warn.div.zero@78:20 compiler.warn.div.zero@83:20 compiler.warn.div.zero@88:20 compiler.warn.div.zero@94:20
import java.util.List; // NOPMD
import java.util.Set; //~ J50001
import java.util.Map; // NOSONAR
import java.util.Queue; //~ J50001
import java.util.Deque; // NOPMD: UnusedLocalVariable
//~^ J50001
import java.util.Collection; // NOSONAR: java:S1128
import java.util.LinkedList; // NOSONAR: squid:S1128
import java.util.Vector; // NOSONAR: java:S1481
//~^ J50001
import java.util.Optional; // nosemgrep
//~^ J50001
import java.util.Iterator; // skipcq
//~^ J50001
// CHECKSTYLE:OFF
import java.util.ArrayList;
// CHECKSTYLE:ON
import java.util.HashMap; //~ J50001
import java.util.HashSet; // vlie:ignore
import java.util.TreeSet; // vlie:ignore unused
import java.util.TreeMap; // vlie:ignore optional
//~^ J50001

class LineMarkers {
    int badPmd = "x"; // NOPMD
    //~^ J08001
    int badSonar = "x"; // NOSONAR
    //~^ J08001
    int badSemgrep = "x"; // nosemgrep
    //~^ J08001
    int badDeepSource = "x"; // skipcq
    //~^ J08001
    int badVlie = "x"; // vlie:ignore
    //~^ J08001
    // CHECKSTYLE:OFF
    int badCheckstyle = "x"; //~ J08001
    // CHECKSTYLE:ON
    void example() {
        int a = 1; // NOPMD: UnusedLocalVariable
        int b = 2; //~ J50002
        int c = 3; // NOSONAR: java:S1481
        int d = 4; //~ J50002
        int e = 5; // vlie:ignore J50002
        int f = 6; //~ J50002
        int g = 7; // NOPMD: PMD.UnusedLocalVariable
    }
    int pmdUnmapped(long v) {
        return (int) (v ^ (v >>> 32)); // NOPMD
        //~^ J54003
    }

    int sonarUnmapped(long v) {
        return (int) (v ^ (v >>> 32)); // NOSONAR
        //~^ J54003
    }

    // CHECKSTYLE:OFF
    int checkstyleUnmapped(long v) {
        return (int) (v ^ (v >>> 32)); //~ J54003
    }
    // CHECKSTYLE:ON
    int mirrorPmd(int x) {
        return x / 0; // NOPMD
        //~^ J32002
    }

    int mirrorSonar(int x) {
        return x / 0; // NOSONAR
        //~^ J32002
    }

    int mirrorSemgrep(int x) {
        return x / 0; // nosemgrep
        //~^ J32002
    }

    int mirrorDeepSource(int x) {
        return x / 0; // skipcq
        //~^ J32002
    }

    int mirrorVlie(int x) {
        return x / 0; // vlie:ignore
        //~^ J32002
    }

    // CHECKSTYLE:OFF
    int mirrorCheckstyle(int x) {
        return x / 0; //~ J32002
    }
    // CHECKSTYLE:ON
}
