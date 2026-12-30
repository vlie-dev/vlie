//! verdict: kotlinc 2.4.20 accept h=2ac23d080008c577 REDUNDANT_PROJECTION@7:27 REDUNDANT_PROJECTION@12:24 REDUNDANT_PROJECTION@15:31
//! tests: K09018 kotlinc-name-on-parameters
class Consumer<in T>

class Primary(
    @param:Suppress("REDUNDANT_PROJECTION") val suppressed: Consumer<in String>?,
    val visible: Consumer<in String>?,
    //~^ K09018 sibling-constructor-parameter
)

@setparam:Suppress("REDUNDANT_PROJECTION")
var property: Consumer<in String>? = null
//~^ K09018 property-outside-setter-parameter-scope
    set(value: Consumer<in String>?) {
        val visible: Consumer<in String>? = value
        //~^ K09018 setter-body-outside-setter-parameter-scope
        field = visible
    }
