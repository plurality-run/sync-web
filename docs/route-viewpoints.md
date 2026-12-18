# Route values and viewpoints

A typed route is `#sync(route alice)` or `#sync(route ("https://b.example" "https://c.example") :steps (1 -3 5))`. In a route value, the optional `:steps` list starts with the local coordinate, then follows the endpoints in order. Relative selectors are interpreted in the upstream view. Lists, strings, and other ordinary values that resemble routes are not interpreted as routes.

An alias in a typed argument is resolved where the argument originates. An alias newly returned by a remote evaluation is resolved where the result is produced, not in the caller's alias table. Crossing a viewpoint projects typed routes into the receiving view. Projection preserves exact endpoint strings, intentional loops, and selectors; it does not rewrite committed evidence. Local operations do not add a viewpoint crossing.

The destination of `evaluate! :route` is live. An unstepped returned typed route can be passed directly as that destination. Any explicit destination `:steps` is rejected before federation, including an empty list or all `-1`. This does not restrict stepped routes used as ordinary arguments or results, or the separate evaluation `:step`.

`evaluate! :prefer-known-route?` defaults to false. When true, the origin may choose a shorter known route to the exact same final URL before dispatch. The option is not inherited; it does not change historical routes, authorize a different incoming route, or retry a denied request.

`recall` accepts explicit selectors and verifies them against witnessed history. A selected older step must be proven under the witnessed ceiling; a later head does not substitute for it. Retained proof can support offline recall; projecting the result does not change its committed digest.
