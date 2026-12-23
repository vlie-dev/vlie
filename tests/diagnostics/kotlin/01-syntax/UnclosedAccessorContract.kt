//! verdict: kotlinc 2.4.20 reject h=efcbdbc6776b0ca2 EXTENSION_PROPERTY_MUST_HAVE_ACCESSORS_OR_BE_ABSTRACT@2:1 SYNTAX@3:30 SYNTAX@3:31 FUNCTION_DECLARATION_WITH_NO_NAME@3:35 SYNTAX@3:35 RETURN_TYPE_MISMATCH@4:16
val String.size: Int
    get() contract [returns() ? ] { //~ K01002 malformed-contract
        return 1
    }

val after: Int = 1
