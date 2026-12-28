//! enable: J43001, J43002, J54001
//! xlint: divzero
//! verdict: javac 25.0.5 accept h=461f257585c492bb compiler.warn.div.zero@13:23 compiler.warn.div.zero@20:23 compiler.warn.div.zero@27:23 compiler.warn.div.zero@35:25 compiler.warn.div.zero@42:25 compiler.warn.div.zero@49:25
import java.util.List;
import java.util.Optional;

class AdvisoryAliases_suppressed_by_foreign_names {
    @SuppressWarnings("optional")
    Optional<String> suppressedByOptionalVlie;

    @SuppressWarnings("return-empty-collection")
    List<String> suppressedByVlieSynonym(int x) {
        int bad = x / 0;
        //            ^ J32002
        return bad == 0 ? null : List.of();
    }

    @SuppressWarnings("PZLA")
    List<String> suppressedBySpotBugsPzla(int x) {
        int bad = x / 0;
        //            ^ J32002
        return bad == 0 ? null : List.of();
    }

    @SuppressWarnings("java:S1168")
    List<String> suppressedBySonarCollection(int x) {
        int bad = x / 0;
        //            ^ J32002
        return bad == 0 ? null : List.of();
    }

    @SuppressWarnings("unnecessary-boxing")
    int suppressedByUnboxingVlie(String s, int x) {
        int a = Integer.valueOf(s).intValue();
        return a + (x / 0);
        //              ^ J32002
    }

    @SuppressWarnings("DM_BOXED_PRIMITIVE_FOR_PARSING")
    int suppressedBySpotBugsParsing(String s, int x) {
        int a = Integer.valueOf(s).intValue();
        return a + (x / 0);
        //              ^ J32002
    }

    @SuppressWarnings("java:S2130")
    int suppressedBySonarParsing(String s, int x) {
        int a = Integer.valueOf(s).intValue();
        return a + (x / 0);
        //              ^ J32002
    }

    int unsuppressedParsing(String s) {
        return Integer.valueOf(s).intValue();
        //     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J54001
    }
}
