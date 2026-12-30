//! expect: none
//! verdict: kotlinc 2.5.0 accept h=1c90d547e945954f RETURN_VALUE_NOT_USED_COERCION@38:15 RETURN_VALUE_NOT_USED_COERCION@43:15 RETURN_VALUE_NOT_USED_COERCION@47:22 RETURN_VALUE_NOT_USED_COERCION@54:15 RETURN_VALUE_NOT_USED_COERCION@61:15
// Regression for #2392: builder receiver constraints flowing through typed
// locals, assignments, destructuring declarations, and delegated properties
// (`Delegate` / `DelegateProvider`) resolve without false K10008 escape errors.
import kotlin.reflect.KProperty

open class BaseBuildee<BBTV>
class DerivedBuildee<DBTV> : BaseBuildee<DBTV>()

fun <FTV> buildDerived(instructions: DerivedBuildee<FTV>.() -> Unit): DerivedBuildee<FTV> =
    DerivedBuildee<FTV>().apply(instructions)

class TargetType

var baseF: BaseBuildee<TargetType>
    get() = BaseBuildee()
    set(_) {}

class Delegate<T>(private var arg: T) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): T = arg
    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
        arg = value
    }
}

var baseH by Delegate(BaseBuildee<TargetType>())

class DelegateProvider<T>(private val arg: T) {
    operator fun provideDelegate(thisRef: Any?, property: KProperty<*>): Delegate<T> = Delegate(arg)
}

var baseJ by DelegateProvider(BaseBuildee<TargetType>())

fun checkBuildeeSupertypeConstraints() {
    buildDerived {
        val baseA: BaseBuildee<TargetType> = this
        baseA.hashCode()
    }
    buildDerived {
        var baseB = BaseBuildee<TargetType>()
        baseB = this
        baseB.hashCode()
    }
    buildDerived {
        val (a: BaseBuildee<TargetType>, b: BaseBuildee<TargetType>) = this to this
        a.hashCode() + b.hashCode()
    }
    buildDerived {
        baseF = this
    }
    buildDerived {
        val baseG: BaseBuildee<TargetType> by Delegate(this)
        baseG.hashCode()
    }
    buildDerived {
        baseH = this
    }
    buildDerived {
        val baseI: BaseBuildee<TargetType> by DelegateProvider(this)
        baseI.hashCode()
    }
    buildDerived {
        baseJ = this
    }
}
