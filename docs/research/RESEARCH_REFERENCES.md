# Research References & Primary Documentation

> **Target:** CapeIt 1.0 Architecture Team  

---

## 1. Official Linux Kernel Documentation
- **CPU Frequency Subsystem:**  
  *Documentation/admin-guide/pm/cpufreq.rst*  
  URL: https://docs.kernel.org/admin-guide/pm/cpufreq.html
- **Intel P-State Driver:**  
  *Documentation/admin-guide/pm/intel_pstate.rst*  
  URL: https://docs.kernel.org/admin-guide/pm/intel_pstate.html
- **AMD P-State Driver:**  
  *Documentation/admin-guide/pm/amd-pstate.rst*  
  URL: https://docs.kernel.org/admin-guide/pm/amd-pstate.html
- **Power Capping (RAPL) Subsystem:**  
  *Documentation/power/powercap/powercap.rst*  
  URL: https://docs.kernel.org/power/powercap/powercap.html
- **ACPI Platform Profile API:**  
  *Documentation/userspace-api/sysfs-platform_profile.rst*  
  URL: https://docs.kernel.org/userspace-api/sysfs-platform_profile.html
- **Hardware Monitoring Subsystem (`hwmon`):**  
  *Documentation/hwmon/sysfs-interface.rst*  
  URL: https://docs.kernel.org/hwmon/sysfs-interface.html
- **Power Supply Subsystem:**  
  *Documentation/power/power_supply_class.rst*  
  URL: https://docs.kernel.org/power/power_supply_class.html
- **PCI Runtime Power Management (RTD3):**  
  *Documentation/power/pci.rst*  
  URL: https://docs.kernel.org/power/pci.html

---

## 2. Hardware Vendor Documentation & APIs
- **NVIDIA Management Library (NVML):**  
  NVIDIA Corporation, *NVML API Reference Guide*  
  URL: https://docs.nvidia.com/deploy/nvml-api/index.html
- **NVIDIA Dynamic Power Management (RTD3):**  
  NVIDIA Driver Documentation, *Chapter 22. PCI-Express Runtime D3 (RTD3) Power Management*  
  URL: https://download.nvidia.com/XFree86/Linux-x86_64/latest/README/dynamicpowermanagement.html
- **AMD GPU Linux Driver (AMDGPU):**  
  Linux Kernel DRM Driver Documentation, *AMDGPU Power Management*  
  URL: https://docs.kernel.org/gpu/amdgpu/thermal.html
- **Intel Architecture Software Developer's Manual (SDM):**  
  *Volume 3B: System Programming Guide, Part 2 (MSR 0x150, MSR 0x610 RAPL)*  
  URL: https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html

---

## 3. Upstream Open Source Reference Projects
- **LACT (Linux AMD Controller Tool):** https://github.com/ilya-zlobintsev/LACT (Architecture benchmark for Rust daemon + UDS IPC)
- **CoolerControl:** https://gitlab.com/coolercontrol/coolercontrol (Fan curve algorithm reference)
- **power-profiles-daemon:** https://gitlab.freedesktop.org/upower/power-profiles-daemon (ACPI platform profile standard)
- **nvml-wrapper:** https://github.com/Cldfire/nvml-wrapper (Rust safe FFI to NVML)
- **Slint GUI Toolkit:** https://slint.dev/ (Official documentation and API reference)
