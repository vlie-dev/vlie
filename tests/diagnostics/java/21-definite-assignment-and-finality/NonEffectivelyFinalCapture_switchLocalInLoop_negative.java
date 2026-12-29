//! tests: J21007 switch-local-in-loop-effectively-final
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0bb71b9750330060
class SwitchLoopEffectivelyFinal {
    void run(char[] chars) {
        int i = 0;
        while (i < chars.length) {
            switch (chars[i++]) {
                case '<':
                    String t = "open";
                    Runnable r = () -> { if (t.isEmpty()) {} };
                    r.run();
                    continue;
                case '.':
                    t = "dot";
                    if (t.isEmpty()) {}
                    continue;
                default:
                    break;
            }
        }
    }
}
