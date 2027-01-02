//! tests: J20003 empty-enhanced-switch-completes-normally
//! tests: J22002 empty-enhanced-switch-completes-normally
//! verdict: javac 27.0.1.1 reject h=b15c908aa6945341 compiler.err.not.exhaustive.statement.details@7:9 compiler.err.not.exhaustive.statement.details@13:9 compiler.err.missing.ret.stmt@15:5

class EmptyEnhancedSwitchNormalCompletion {
    void reachableStatementAfterEmptyEnhancedSwitch(Object o) {
        switch (o) {}
        //~^ J22002 empty-enhanced-switch-completes-normally
        int after = 1;
    }

    int missingReturnAfterEmptyEnhancedSwitch(Object o) {
        switch (o) {}
        //~^ J22002 empty-enhanced-switch-completes-normally
    }
    //~^ J20003 empty-enhanced-switch-completes-normally
}
