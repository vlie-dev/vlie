//! tests: J50003 suppressed-by-foreign-names
//! enable: J50002, J50003
//! xlint: divzero
//! verdict: javac 27.0.1.1 accept h=967eeab1148cd946 compiler.warn.div.zero@11:20
class DeadStore_suppressed_by_foreign_names {
    @SuppressWarnings("UnusedVariable")
    int suppressedByErrorProne(int n) {
        int x = n;
        x = x + 1;
        x = 2;
        return x / 0;
        //         ^ J32002
    }

    @SuppressWarnings("DLS_DEAD_LOCAL_STORE")
    int suppressedBySpotBugsPattern(int n) {
        int unused = 1;
        //  ^^^^^^ J50002
        int x = n;
        x = x + 1;
        x = 2;
        return x;
    }

    @SuppressWarnings("DLS")
    int suppressedBySpotBugsAbbrev(int n) {
        int unused = 2;
        //  ^^^^^^ J50002
        int x = n;
        x = x + 1;
        x = 2;
        return x;
    }

    @SuppressWarnings("PMD.UnusedAssignment")
    int suppressedByPmdRule(int n) {
        int unused = 3;
        //  ^^^^^^ J50002
        int x = n;
        x = x + 1;
        x = 2;
        return x;
    }

    @SuppressWarnings("java:S1854")
    int suppressedBySonarJava(int n) {
        int unused = 4;
        //  ^^^^^^ J50002
        int x = n;
        x = x + 1;
        x = 2;
        return x;
    }

    @SuppressWarnings("squid:S1854")
    int suppressedBySonarSquid(int n) {
        int unused = 5;
        //  ^^^^^^ J50002
        int x = n;
        x = x + 1;
        x = 2;
        return x;
    }

    @SuppressWarnings("dls")
    int wrongCaseStillReports(int n) {
        int x = n;
        x = x + 1;
     // ^ J50003 overwritten-before-read
        x = 2;
        return x;
    }
}
