using System.Text.Json;
using LibreHardwareMonitor.Hardware;

namespace SensorBridge;

// Reads CPU/GPU temperatures through LibreHardwareMonitorLib and writes them to
// %LOCALAPPDATA%\PerformanceTracker\sensors.json once a second.
// Exits on its own when the UI stops updating the heartbeat file.
internal static class Program
{
    private static readonly string DataDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "PerformanceTracker");

    private static readonly string OutFile = Path.Combine(DataDir, "sensors.json");
    private static readonly string HeartbeatFile = Path.Combine(DataDir, "heartbeat");
    private static readonly string LogFile = Path.Combine(DataDir, "sensor_debug.log");

    [STAThread]
    private static int Main()
    {
        using var mutex = new Mutex(true, "PerformanceTrackerBridge", out bool first);
        if (!first)
            return 0;

        Directory.CreateDirectory(DataDir);

        // ---------- LOG: start of process ----------
        TryWriteLog("Process started");

        var computer = new Computer
        {
            IsCpuEnabled = true,
            IsGpuEnabled = true,
            IsMotherboardEnabled = true,
        };

        string? openError = null;
        try
        {
            computer.Open();
            TryWriteLog("Open succeeded, hardware count = " + computer.Hardware.Count);
        }
        catch (Exception e)
        {
            openError = e.Message + "\n" + e.StackTrace;
            TryWriteLog("Open exception: " + openError);
        }

        // Dump hardware tree right after Open (whether success or fail)
        try
        {
            DumpHardwareTree(computer);
        }
        catch { /* ignore - log already written */ }

        while (true)
        {
            string? loopError = openError;

            try
            {
                if (loopError is null)
                {
                    // Update each hardware item individually so one failure doesn't kill the loop
                    foreach (var hardware in computer.Hardware)
                    {
                        try { Update(hardware); }
                        catch { /* ignore per-hardware failures */ }
                    }

                    var cpu = PickCpuTemp(computer);
                    var gpu = PickGpuTemp(computer);
                    var cpuName = PickName(computer, HardwareType.Cpu);
                    var gpuName = PickName(computer, HardwareType.GpuAmd, HardwareType.GpuNvidia, HardwareType.GpuIntel);

                    var payload = new Dictionary<string, object?>
                    {
                        ["ts"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),
                        ["cpu_temp"] = Round(cpu),
                        ["gpu_temp"] = Round(gpu),
                        ["cpu_name"] = cpuName,
                        ["gpu_name"] = gpuName,
                        ["error"] = null,
                    };
                    File.WriteAllText(OutFile, JsonSerializer.Serialize(payload));
                }
                else
                {
                    var payload = new Dictionary<string, object?>
                    {
                        ["ts"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),
                        ["cpu_temp"] = null,
                        ["gpu_temp"] = null,
                        ["cpu_name"] = null,
                        ["gpu_name"] = null,
                        ["error"] = loopError,
                    };
                    File.WriteAllText(OutFile, JsonSerializer.Serialize(payload));
                }
            }
            catch (Exception e)
            {
                loopError = e.Message + "\n" + e.StackTrace;
                TryWriteLog("Loop exception: " + loopError);
                try
                {
                    File.WriteAllText(OutFile, JsonSerializer.Serialize(new Dictionary<string, object?>
                    {
                        ["ts"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),
                        ["cpu_temp"] = null,
                        ["gpu_temp"] = null,
                        ["cpu_name"] = null,
                        ["gpu_name"] = null,
                        ["error"] = loopError,
                    }));
                }
                catch { }
            }

            if (!StillAlive(HeartbeatFile, started: DateTime.UtcNow))
                return 0;

            Thread.Sleep(1000);
        }
    }

    // ---------- Helper: write log without silent swallow ----------
    private static void TryWriteLog(string message)
    {
        try
        {
            var lines = new List<string> { $"[{DateTime.Now:HH:mm:ss}] {message}" };
            File.AppendAllLines(LogFile, lines);
        }
        catch (Exception writeEx)
        {
            // Fallback: write to console if File.AppendAllLines fails (e.g. during early init)
            try { System.Diagnostics.Debug.WriteLine("SensorBridge log failed: " + writeEx.Message); }
            catch { }
        }
    }

    // ---------- Helper: dump hardware tree ----------
    private static void DumpHardwareTree(Computer computer)
    {
        var lines = new List<string> { $"=== Hardware Tree @ {DateTime.Now} ===" };
        if (computer.Hardware.Count == 0)
        {
            lines.Add("  (no hardware devices - see Open exception above)");
        }
        else
        {
            foreach (var hw in computer.Hardware)
            {
                lines.Add($"  [Hardware] {hw.Name} (Type: {hw.HardwareType})");
                foreach (var sub in hw.SubHardware)
                {
                    lines.Add($"    [SubHardware] {sub.Name} (Type: {sub.HardwareType})");
                    foreach (var sensor in sub.Sensors)
                    {
                        lines.Add($"      [Sensor] {sensor.Name} ({sensor.SensorType}) = {sensor.Value} (min={sensor.Min}, max={sensor.Max})");
                    }
                }
                foreach (var sensor in hw.Sensors)
                {
                    lines.Add($"    [Sensor] {sensor.Name} ({sensor.SensorType}) = {sensor.Value} (min={sensor.Min}, max={sensor.Max})");
                }
            }
        }
        try { File.WriteAllLines(LogFile, lines); }
        catch { /* best-effort only */ }
    }

    private static double? Round(ISensor? sensor)
    {
        if (sensor is not { Value: float v } || float.IsNaN(v) || float.IsInfinity(v) || v <= 0f)
            return null;
        return Math.Round((double)v, 1);
    }

    private static bool StillAlive(string heartbeat, DateTime started)
    {
        try
        {
            if (File.Exists(heartbeat))
                return DateTime.UtcNow - File.GetLastWriteTimeUtc(heartbeat) <= TimeSpan.FromSeconds(10);
            return DateTime.UtcNow - started <= TimeSpan.FromSeconds(15);
        }
        catch { return true; }
    }

    private static void Update(IHardware hardware)
    {
        try { hardware.Update(); } catch { }
        foreach (var sub in hardware.SubHardware)
            Update(sub);
    }

    private static IEnumerable<IHardware> Flatten(IHardware hardware)
    {
        yield return hardware;
        foreach (var sub in hardware.SubHardware)
            foreach (var child in Flatten(sub))
                yield return child;
    }

    private static ISensor? PickTemp(Computer computer, Func<string, HardwareType, int> score)
    {
        ISensor? best = null;
        var bestScore = 0;
        foreach (var hardware in computer.Hardware)
        {
            foreach (var hw in Flatten(hardware))
            {
                foreach (var sensor in hw.Sensors)
                {
                    if (sensor.SensorType != SensorType.Temperature || sensor.Value is not float value)
                        continue;
                    if (float.IsNaN(value) || value <= 0f)
                        continue;
                    var points = score(sensor.Name, hw.HardwareType);
                    if (points > bestScore)
                    {
                        bestScore = points;
                        best = sensor;
                    }
                }
            }
        }
        return best;
    }

    private static ISensor? PickCpuTemp(Computer computer) => PickTemp(computer, (name, type) =>
    {
        var n = name.ToLowerInvariant();
        if (type == HardwareType.Cpu)
        {
            // Priority: Tctl/Tdie > Package > Core > other
            if (n.Contains("tctl/tdie")) return 100;
            if (n.Contains("tdie")) return 95;
            if (n.Contains("tctl")) return 90;
            if (n.Contains("package")) return 80;
            if (n.Contains("cpu core") || n.Contains("core average")) return 75;
            if (n.Contains("ccd") && n.Contains("max")) return 72;
            if (n.StartsWith("ccd")) return 70;
            if (n.StartsWith("core #")) return 40;
            return 30;
        }
        if (type == HardwareType.Motherboard || type == HardwareType.SuperIO)
        {
            if (n.Contains("cpu")) return 50;
        }
        return 0;
    });

    private static ISensor? PickGpuTemp(Computer computer) => PickTemp(computer, (name, type) =>
    {
        var n = name.ToLowerInvariant();
        // AMD iGPU (Rembrandt / Radeon 660M) biasanya pakai nama "GFX", "GPU Core", "Hot Spot", "Edge"
        if (type is HardwareType.GpuAmd or HardwareType.GpuNvidia or HardwareType.GpuIntel)
        {
            if (n == "gpu core" || n == "gpu") return 100;
            if (n.Contains("hot spot")) return 90;
            if (n.Contains("edge")) return 85;
            if (n.StartsWith("gpu") && !n.Contains("memory") && !n.Contains("vdd") && !n.Contains("liquid") && !n.Contains("plx")) return 70;
            // AMD iGPU fallback: "gfx" is commonly used as sensor name on Ryzen mobile
            if (n.Contains("gfx")) return 70;
            return 40;
        }
        if (type == HardwareType.Motherboard || type == HardwareType.SuperIO)
        {
            if (n.StartsWith("gpu") && !n.Contains("memory")) return 20;
        }
        return 0;
    });

    private static string? PickName(Computer computer, params HardwareType[] types)
    {
        foreach (var hardware in computer.Hardware)
        {
            foreach (var hw in Flatten(hardware))
            {
                if (types.Contains(hw.HardwareType) && !string.IsNullOrWhiteSpace(hw.Name))
                    return hw.Name.Trim();
            }
        }
        return null;
    }
}