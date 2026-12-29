# River tour

A river carries **water** from high land to the sea.

The delta is where it slows down. Read more at [the example page](https://example.com/rivers).

The flow is $Q = v A$.

```rust
fn flow(speed: f64, area: f64) -> f64 { speed * area } // The flow grows with the speed of the water and with the area that it fills, up to the banks
```

```mermaid
flowchart LR
  Spring --> River --> Sea
```

```show
<div style="display:flex;gap:8px"><div style="border:1px solid var(--border);padding:8px">Upstream</div><div style="border:1px solid var(--border);padding:8px">Downstream</div></div>
```

```check
{"question":"Where does a river slow down?","options":["At its spring","In its delta"],"answer":1,"explanation":"The land is flat there."}
```

| Part | Speed |
| --- | --- |
| Spring | fast |
| Delta | slow |
