//! release: 21
class JavaEnhancedSwitchExits {
    sealed interface Choice permits First, Second { }
    final static class First implements Choice { }
    final static class Second implements Choice { }

    boolean run() { return true; }
    void everyArmReturns(JavaEnhancedSwitchExits a, Choice c) {
        if (a == null) {
            switch (c) {
                case First first -> { return; }
                case Second second -> { return; }
            }
        }
        a.run();
    }
    void oneArmBreaks(JavaEnhancedSwitchExits a, Choice c) {
        if (a == null) {
            switch (c) {
                case First first -> { break; }
                case Second second -> { return; }
            }
        }
        a.run();
    }
}
