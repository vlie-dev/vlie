//! tests: J09011 raw-value-to-parameterized-type
//! varies: enables unchecked warnings via javac's -warnunchecked alias
//! options: -warnunchecked
//! verdict: javac 27.0.1.1 accept h=f2c8967e3ee0fe40 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@10:30
import java.util.List;

class WarnUncheckedFlagAlias {
    @SuppressWarnings("rawtypes")
    void run(List raw) {
        List<String> names = raw;
        //~^ J09011 raw-value-to-parameterized-type
    }
}
