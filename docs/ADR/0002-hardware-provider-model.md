# ADR 0002: Dynamic Hardware Provider Registration & Capability Reflection

## Status
Accepted

## Context
Linux hardware variations (Intel vs AMD, NVIDIA dGPU vs AMD Radeon vs Intel Arc, presence/absence of battery charge thresholds or platform profiles) mean that static hardware assumptions inevitably fail across different machines. Hardcoding driver paths or assuming specific hardware causes crashes or renders non-functional dummy controls.

## Decision
Adopt a dynamic runtime discovery model using the `HardwareProvider` trait:
- Providers implement `probe(&self) -> Result<bool>` to detect physical hardware and kernel interface writability at daemon startup.
- Providers return a `ProviderDescriptor` containing a list of supported `Capability` items, explicitly declaring whether each capability is `ReadOnly` or `ReadWrite`.
- The daemon registers active providers in a central `ProviderRegistry`.
- Unsupported capabilities are completely omitted from the schema. The CLI and GUI dynamically render only verified, operational controls ("Zero Fake Controls" philosophy).

## Consequences
- **Positive:** Immune to hardware variations; eliminates dummy/broken controls in user interfaces; graceful degradation on missing drivers or unsupported firmware.
- **Negative:** Provider dispatch involves dynamic dispatch (`Arc<dyn CpuProvider>`) and initial probing logic at startup.
