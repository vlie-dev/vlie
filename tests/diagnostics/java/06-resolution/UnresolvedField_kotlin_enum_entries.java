//! kotlin-module-name: enum-probe
//! verdict: javac 27.0.1.1 reject h=fcf2ccd5539a135c compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:42
import kotlin.LazyThreadSafetyMode;
import kotlin.enums.EnumEntries;

class Use {
    EnumEntries<LazyThreadSafetyMode> ok = LazyThreadSafetyMode.getEntries();
    Object missing = LazyThreadSafetyMode.entries; //~ J06006 field-missing-from-class-file-type
}
