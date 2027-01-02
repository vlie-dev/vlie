// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of the annotations of `../serialization-runtime.jar`, which
// kotlinc 2.4.20 compiled against the stubs next to it.

package lib.meta

import kotlinx.serialization.MetaSerializable

@MetaSerializable
annotation class Top

class Marks {
    @MetaSerializable
    annotation class Meta

    annotation class Plain

    @MetaSerializable
    annotation class Outer {
        annotation class Inner
    }
}
