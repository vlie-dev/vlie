// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p

@DslMarker annotation class HtmlDsl
@HtmlDsl open class HtmlTag
class Outer {
    @DslMarker annotation class HtmlDsl
}
@Outer.HtmlDsl open class NestedTag
@DslMarker annotation class `My$Dsl`
@`My$Dsl` open class DollarMidTag
@DslMarker annotation class `$Dsl`
@`$Dsl` open class DollarLeadTag
