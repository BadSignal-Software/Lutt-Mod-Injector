using System.Diagnostics;
using System.IO.Compression;
using System.Reflection;
using System.Text.Json;
using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace LuttInjector;

// ───────────────────────── Config ─────────────────────────
record ModDef(string name, string repo, string? note = null, bool requiresPython = false, string? folder = null);
record Config(string gameFolderName, string steamAppId, string branch, List<ModDef> mods);

// Tracks which files each mod installed so it can be cleanly uninstalled.
class Manifest
{
    public Dictionary<string, List<string>> Installed { get; set; } = new();
}

static class Program
{
    [STAThread]
    static void Main()
    {
        var crashLog = Path.Combine(
            Path.GetDirectoryName(Environment.ProcessPath) ?? AppContext.BaseDirectory, "LuttInjector-crash.log");

        void Report(Exception ex)
        {
            try { File.WriteAllText(crashLog, ex.ToString()); } catch { }
            MessageBox.Show("Light Up The Town Mod Injector hit an error:\n\n" + ex.Message +
                            "\n\nFull details saved to:\n" + crashLog, "LuttInjector",
                            MessageBoxButtons.OK, MessageBoxIcon.Error);
        }

        try
        {
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
            Application.ThreadException += (_, e) => Report(e.Exception);
            AppDomain.CurrentDomain.UnhandledException += (_, e) => Report((Exception)e.ExceptionObject);
            ApplicationConfiguration.Initialize();
            Application.Run(new MainForm());
        }
        catch (Exception ex) { Report(ex); }
    }
}

// ───────────────────────── Game discovery ─────────────────────────
static class GameLocator
{
    public static string? FindWin64(string gameFolderName)
    {
        foreach (var lib in SteamLibraries())
        {
            var p = Path.Combine(lib, "steamapps", "common", gameFolderName,
                                 "LightUpTheTown", "Binaries", "Win64");
            if (Directory.Exists(p)) return p;
        }
        return null;
    }

    static IEnumerable<string> SteamLibraries()
    {
        var roots = new List<string>();
        foreach (var hive in new[] { Registry.CurrentUser, Registry.LocalMachine })
        foreach (var key in new[] { @"Software\Valve\Steam", @"SOFTWARE\WOW6432Node\Valve\Steam" })
        {
            try
            {
                using var k = hive.OpenSubKey(key);
                var v = (k?.GetValue("SteamPath") ?? k?.GetValue("InstallPath")) as string;
                if (!string.IsNullOrEmpty(v)) roots.Add(v.Replace('/', '\\'));
            }
            catch { }
        }
        roots.Add(@"C:\SteamLibrary");
        roots.Add(@"C:\Program Files (x86)\Steam");

        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var r in roots)
        {
            if (seen.Add(r)) yield return r;
            var vdf = Path.Combine(r, "steamapps", "libraryfolders.vdf");
            if (!File.Exists(vdf)) continue;
            string vdfText;
            try { vdfText = File.ReadAllText(vdf); } catch { continue; }
            foreach (Match m in Regex.Matches(vdfText, "\"path\"\\s+\"([^\"]+)\""))
            {
                var p = m.Groups[1].Value.Replace(@"\\", @"\");
                if (seen.Add(p)) yield return p;
            }
        }
    }
}

// ───────────────────────── Installer ─────────────────────────
class Installer
{
    readonly HttpClient http = new();
    readonly Action<string> log;
    readonly string win64;
    readonly string ue4ss;
    readonly string modsDir;
    readonly string manifestPath;
    Manifest manifest = new();

    public Installer(string win64Path, Action<string> logger)
    {
        win64 = win64Path;
        ue4ss = Path.Combine(win64, "ue4ss");
        modsDir = Path.Combine(ue4ss, "Mods");
        manifestPath = Path.Combine(win64, "luttinjector.json");
        log = logger;
        http.DefaultRequestHeaders.UserAgent.ParseAdd("LuttInjector/1.0");
        http.Timeout = TimeSpan.FromMinutes(5);
        LoadManifest();
    }

    void LoadManifest()
    {
        try
        {
            if (File.Exists(manifestPath))
                manifest = JsonSerializer.Deserialize<Manifest>(File.ReadAllText(manifestPath)) ?? new();
        }
        catch { manifest = new(); }
    }

    void SaveManifest() =>
        File.WriteAllText(manifestPath,
            JsonSerializer.Serialize(manifest, new JsonSerializerOptions { WriteIndented = true }));

    public bool IsInstalled(string repo) => manifest.Installed.ContainsKey(repo);

    // ── UE4SS runtime: dwmapi.dll proxy + ue4ss\UE4SS.dll, settings, signatures, default mods ──
    public bool UE4SSPresent() =>
        File.Exists(Path.Combine(win64, "dwmapi.dll")) && File.Exists(Path.Combine(ue4ss, "UE4SS.dll"));

    // Downloads the official UE4SS build from GitHub when its files are missing (or when force = true).
    // Existing settings, mods, mods.txt/json and signatures are never overwritten; only the two core DLLs are.
    public async Task EnsureUE4SSAsync(bool force, string repo = "UE4SS-RE/RE-UE4SS", string tag = "experimental-latest")
    {
        if (!force && UE4SSPresent()) { log("UE4SS already installed."); return; }
        log("=== UE4SS runtime ===");
        var work = Path.Combine(Path.GetTempPath(), "LuttInjector_ue_" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(work);
        try
        {
            // Try the experimental build first (matches the dwmapi.dll + ue4ss\\ layout), then the latest stable release.
            var sources = new[]
            {
                $"https://api.github.com/repos/{repo}/releases/tags/{tag}",
                $"https://api.github.com/repos/{repo}/releases/latest",
            };
            string? url = null, assetName = null;
            foreach (var api in sources)
            {
                try
                {
                    log("Looking up UE4SS release: " + api.Substring(api.IndexOf("/repos/") + 7));
                    using var doc = JsonDocument.Parse(await http.GetStringAsync(api));
                    var assets = doc.RootElement.GetProperty("assets").EnumerateArray()
                        .Select(a => (name: a.GetProperty("name").GetString() ?? "",
                                      url: a.GetProperty("browser_download_url").GetString() ?? ""))
                        .Where(a => a.name.EndsWith(".zip", StringComparison.OrdinalIgnoreCase) &&
                                    !a.name.Contains("zDEV", StringComparison.OrdinalIgnoreCase) &&
                                    !a.name.Contains("Signatures", StringComparison.OrdinalIgnoreCase) &&
                                    !a.name.Contains("config", StringComparison.OrdinalIgnoreCase))
                        .ToList();
                    // Prefer UE4SS_v*.zip, otherwise any remaining UE4SS*.zip
                    var pick = assets.FirstOrDefault(a => a.name.StartsWith("UE4SS_v", StringComparison.OrdinalIgnoreCase));
                    if (pick.name == null) pick = assets.FirstOrDefault(a => a.name.Contains("UE4SS", StringComparison.OrdinalIgnoreCase));
                    if (pick.name != null) { url = pick.url; assetName = pick.name; break; }
                    log("No matching zip. Assets seen: " + string.Join(", ", assets.Select(a => a.name)));
                }
                catch (Exception e) { log("  lookup failed: " + e.Message); }
            }
            if (url == null) throw new Exception("Could not find a UE4SS zip on GitHub (check your internet connection).");

            log($"Downloading {assetName}");
            var zipPath = Path.Combine(work, "ue4ss.zip");
            using (var resp = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead))
            {
                resp.EnsureSuccessStatusCode();
                await using var fs = File.Create(zipPath);
                await resp.Content.CopyToAsync(fs);
            }
            var root = Path.Combine(work, "x");
            ZipFile.ExtractToDirectory(zipPath, root);

            // New layout: dwmapi.dll at zip root + ue4ss\ folder. Old layout: everything at root.
            var ueSub = Path.Combine(root, "ue4ss");
            var srcRoot = Directory.Exists(ueSub) ? ueSub : root;
            Directory.CreateDirectory(ue4ss);

            var proxy = Directory.GetFiles(root, "dwmapi.dll", SearchOption.TopDirectoryOnly).FirstOrDefault();
            if (proxy == null) throw new Exception("dwmapi.dll not found in the UE4SS package.");
            File.Copy(proxy, Path.Combine(win64, "dwmapi.dll"), true);
            log("Installed dwmapi.dll");

            int n2 = 0;
            foreach (var file in Directory.GetFiles(srcRoot, "*", SearchOption.AllDirectories))
            {
                var rel = Path.GetRelativePath(srcRoot, file);
                if (srcRoot == root && rel.Equals("dwmapi.dll", StringComparison.OrdinalIgnoreCase)) continue;
                var dest = Path.Combine(ue4ss, rel);
                var isCore = Path.GetFileName(dest).Equals("UE4SS.dll", StringComparison.OrdinalIgnoreCase);
                if (File.Exists(dest) && !isCore) continue;          // keep user's settings / mods
                Directory.CreateDirectory(Path.GetDirectoryName(dest)!);
                File.Copy(file, dest, true);
                n2++;
            }
            if (!UE4SSPresent())
                throw new Exception("Install finished but dwmapi.dll / ue4ss\\UE4SS.dll are still missing.");
            log($"Installed UE4SS ({n2} file(s)). Verified: dwmapi.dll + ue4ss\\UE4SS.dll present.");
            log("Run the game once so UE4SS can finish setting itself up.");
        }
        finally { try { Directory.Delete(work, true); } catch { } }
    }

    // ── Install / update one repo ──
    public async Task InstallAsync(ModDef mod, string branch)
    {
        log($"=== {mod.name} ===");
        var work = Path.Combine(Path.GetTempPath(), "LuttInjector_" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(work);
        try
        {
            // 1. Download repo source archive
            var url = $"https://github.com/{mod.repo}/archive/refs/heads/{branch}.zip";
            log($"Downloading {url}");
            var zipPath = Path.Combine(work, "repo.zip");
            using (var resp = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead))
            {
                resp.EnsureSuccessStatusCode();
                await using var fs = File.Create(zipPath);
                await resp.Content.CopyToAsync(fs);
            }
            var repoDir = Path.Combine(work, "repo");
            ZipFile.ExtractToDirectory(zipPath, repoDir);
            // GitHub wraps everything in a single top-level folder.
            var top = Directory.GetDirectories(repoDir);
            if (top.Length == 1 && Directory.GetFiles(repoDir).Length == 0) repoDir = top[0];

            var copied = new List<string>();
            log("Repo contents:");
            foreach (var e in Directory.GetFileSystemEntries(repoDir).OrderBy(x => x))
            {
                if (Directory.Exists(e))
                {
                    var kids = Directory.GetFileSystemEntries(e).Select(k => Path.GetFileName(k) + (Directory.Exists(k) ? "/" : "")).Take(10);
                    log($"  {Path.GetFileName(e)}/  [{string.Join(", ", kids)}]");
                }
                else log($"  {Path.GetFileName(e)} ({new FileInfo(e).Length:N0} B)");
            }

            // 2. Loader (UE4SS proxy dll) – only if the game doesn't have it yet
            var dll = Directory.GetFiles(repoDir, "dwmapi.dll", SearchOption.TopDirectoryOnly).FirstOrDefault();
            if (dll != null)
            {
                var target = Path.Combine(win64, "dwmapi.dll");
                if (!File.Exists(target))
                {
                    File.Copy(dll, target);
                    log("Installed UE4SS loader (dwmapi.dll).");
                    copied.Add("dwmapi.dll");
                }
                else log("dwmapi.dll already present, leaving it alone.");
            }

            // 3. Payloads: scan the repo itself first (mods may sit in sub-folders such as MultiplayerMod/),
            //    and fall back to any .zip packages in the repo root if nothing was found.
            var repoName = mod.repo.Split('/')[1];
            int countBefore = copied.Count;
            InstallPayload(repoName, repoDir, copied, mod.folder, isRepoRoot: true);

            if (copied.Count == countBefore)
            {
                foreach (var z in Directory.GetFiles(repoDir, "*.zip", SearchOption.TopDirectoryOnly))
                {
                    var d = Path.Combine(work, "pl_" + Path.GetFileNameWithoutExtension(z));
                    log($"Found package {Path.GetFileName(z)}");
                    await EnsureRealZipAsync(z, mod.repo, branch);
                    ZipFile.ExtractToDirectory(z, d);
                    InstallPayload(Path.GetFileNameWithoutExtension(z), d, copied, mod.folder, isRepoRoot: false);
                }
            }

            if (copied.Count == 0)
                log("WARNING: nothing recognisable as a UE4SS mod was found in this repo.");

            // Verify: which mod folders did this install and will they load?
            var prefix = Path.Combine("ue4ss", "Mods") + Path.DirectorySeparatorChar;
            foreach (var m in copied.Where(c => c.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                                     .Select(c => c.Substring(prefix.Length).Split(Path.DirectorySeparatorChar)[0])
                                     .Distinct(StringComparer.OrdinalIgnoreCase))
            {
                var en = File.Exists(Path.Combine(modsDir, m, "enabled.txt"));
                log($"  mod folder '{m}': enabled.txt {(en ? "present" : "MISSING (mod will not load)")}");
            }

            // 4. Prereqs
            if (mod.requiresPython && !PythonAvailable())
                log("NOTE: Python 3 was not found on PATH. Install it from python.org (tick 'Add to PATH').");

            manifest.Installed[mod.repo] = copied;
            SaveManifest();
            log($"Done: {copied.Count} file(s) installed.");
        }
        finally
        {
            try { Directory.Delete(work, true); } catch { }
        }
    }

    // GitHub's repo archive contains only a ~130-byte text "pointer" for Git LFS files instead of the real
    // file. Detect that, and fetch the real file through github.com/<repo>/raw/<branch>/<file> (resolves LFS).
    async Task EnsureRealZipAsync(string zipPath, string repo, string branch)
    {
        var name = Path.GetFileName(zipPath);
        var info = new FileInfo(zipPath);
        bool IsZip()
        {
            using var f = File.OpenRead(zipPath);
            var b = new byte[2];
            return f.Read(b, 0, 2) == 2 && b[0] == 'P' && b[1] == 'K';
        }
        if (info.Length < 4096 && !IsZip())
        {
            var head = File.ReadAllText(zipPath);
            if (head.StartsWith("version https://git-lfs", StringComparison.OrdinalIgnoreCase))
            {
                log($"{name} is a Git LFS pointer - downloading the real file...");
                var url = $"https://github.com/{repo}/raw/{branch}/{Uri.EscapeDataString(name)}";
                using var resp = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead);
                resp.EnsureSuccessStatusCode();
                await using var fs = File.Create(zipPath);
                await resp.Content.CopyToAsync(fs);
            }
        }
        if (!IsZip())
            throw new Exception($"{name} is not a valid zip file (download failed or file is corrupt).");
    }

    static readonly string[] SkipDiscover = { ".git", ".github", "Github data", "old" };
    static readonly string[] SkipCopy = { ".git", ".github", "Github data" };
    static readonly string[] RepoRootJunk = { "dwmapi.dll", "README.md", ".gitattributes", ".gitignore", "LICENSE" };

    static bool Skipped(string root, string path) =>
        Path.GetRelativePath(root, path).Split(Path.DirectorySeparatorChar)
            .Any(seg => SkipDiscover.Contains(seg, StringComparer.OrdinalIgnoreCase));

    // All mods share one structure (Mods\<Name>\ with enabled.txt / modmanager.json / scripts), wherever
    // they sit in the repo: inside a ue4ss\ folder, a Mods\ folder, or as plain sub-folders.
    void InstallPayload(string name, string dir, List<string> copied, string? folderOverride, bool isRepoRoot)
    {
        // Case A: contains a ue4ss folder → merge into Win64/ue4ss
        var ue = FindDir(dir, "ue4ss", 5);
        if (ue != null)
        {
            log($"[{name}] ue4ss layout ({Path.GetRelativePath(dir, ue)}) → merging");
            var before = ExistingMods();
            MergeTree(ue, ue4ss, copied, protectExistingIni: true);
            EnableNewMods(Path.Combine(ue, "Mods"), before);
            return;
        }

        // Case B: contains a Mods folder
        var mods = FindDir(dir, "Mods", 5);
        if (mods != null)
        {
            log($"[{name}] Mods layout ({Path.GetRelativePath(dir, mods)}) → merging");
            var before = ExistingMods();
            MergeTree(mods, modsDir, copied, protectExistingIni: true);
            EnableNewMods(mods, before);
            return;
        }

        // Case C: the payload itself and/or sub-folders are mod folders. Outermost matches only.
        var modFolders = new List<string>();
        bool rootIsMod = isRepoRoot
            ? Directory.Exists(Path.Combine(dir, "Scripts")) || Directory.Exists(Path.Combine(dir, "dlls"))
            : LooksLikeMod(dir);
        if (rootIsMod) modFolders.Add(dir);
        else
            foreach (var sub in Directory.GetDirectories(dir, "*", SearchOption.AllDirectories)
                                         .OrderBy(x => x.Length))
                if (!Skipped(dir, sub) && LooksLikeMod(sub) &&
                    !modFolders.Any(m => sub.StartsWith(m + Path.DirectorySeparatorChar)))
                    modFolders.Add(sub);

        if (modFolders.Count == 0) { log($"[{name}] no mod folders found."); return; }
        log($"[{name}] found {modFolders.Count} mod folder(s): " +
            string.Join(", ", modFolders.Select(f => f == dir ? "(repo root)" : Path.GetRelativePath(dir, f))));

        foreach (var mf in modFolders)
        {
            // Explicit name from mods.json wins when the repo holds exactly one mod.
            var modName = folderOverride != null && modFolders.Count == 1
                ? folderOverride
                : (mf == dir ? name : Path.GetFileName(mf));
            var dest = Path.Combine(modsDir, modName);
            log($"[{name}] → ue4ss\\Mods\\{modName}");
            MergeTree(mf, dest, copied, protectExistingIni: false, relBase: null, skipRootJunk: mf == dir && isRepoRoot);
            EnableMod(modName);
        }
    }

    static bool LooksLikeMod(string d) =>
        Directory.Exists(Path.Combine(d, "Scripts")) ||
        Directory.Exists(Path.Combine(d, "dlls")) ||
        File.Exists(Path.Combine(d, "enabled.txt")) ||
        File.Exists(Path.Combine(d, "modmanager.json"));

    static string? FindDir(string root, string name, int maxDepth)
    {
        var q = new Queue<(string, int)>();
        q.Enqueue((root, 0));
        while (q.Count > 0)
        {
            var (cur, depth) = q.Dequeue();
            foreach (var sub in Directory.GetDirectories(cur))
            {
                var n = Path.GetFileName(sub);
                if (SkipDiscover.Contains(n, StringComparer.OrdinalIgnoreCase)) continue;
                if (n.Equals(name, StringComparison.OrdinalIgnoreCase)) return sub;
                if (depth + 1 < maxDepth) q.Enqueue((sub, depth + 1));
            }
        }
        return null;
    }

    void MergeTree(string src, string dst, List<string> copied, bool protectExistingIni, string? relBase = null, bool skipRootJunk = false)
    {
        foreach (var file in Directory.GetFiles(src, "*", SearchOption.AllDirectories))
        {
            var rel = Path.GetRelativePath(src, file);
            if (rel.Split(Path.DirectorySeparatorChar).Any(seg => SkipCopy.Contains(seg, StringComparer.OrdinalIgnoreCase))) continue;
            if (skipRootJunk && !rel.Contains(Path.DirectorySeparatorChar) &&
                RepoRootJunk.Contains(rel, StringComparer.OrdinalIgnoreCase)) continue;
            var target = Path.Combine(dst, rel);
            // Keep the user's own UE4SS settings / mod load list.
            if (protectExistingIni && File.Exists(target) &&
                (target.EndsWith(".ini", StringComparison.OrdinalIgnoreCase) ||
                 Path.GetFileName(target).Equals("mods.txt", StringComparison.OrdinalIgnoreCase) ||
                 Path.GetFileName(target).Equals("mods.json", StringComparison.OrdinalIgnoreCase)))
                continue;
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            File.Copy(file, target, true);
            copied.Add(Path.GetRelativePath(win64, target));
        }
    }

    HashSet<string> ExistingMods() =>
        Directory.Exists(modsDir)
            ? Directory.GetDirectories(modsDir).Select(Path.GetFileName).Select(n => n!).ToHashSet(StringComparer.OrdinalIgnoreCase)
            : new HashSet<string>(StringComparer.OrdinalIgnoreCase);

    // Enable only mods that are NEW and carry a modmanager.json (the BadSignal convention).
    // Mods that already existed keep whatever enabled/disabled state the user chose.
    void EnableNewMods(string modsSrc, HashSet<string> before)
    {
        if (!Directory.Exists(modsSrc)) return;
        foreach (var d in Directory.GetDirectories(modsSrc))
        {
            var n = Path.GetFileName(d);
            if (before.Contains(n)) continue;
            if (File.Exists(Path.Combine(d, "modmanager.json"))) EnableMod(n);
        }
    }

    // Your mods load via enabled.txt (UE4SS honours it regardless of mods.txt / mods.json).
    void EnableMod(string modName)
    {
        var modPath = Path.Combine(modsDir, modName);
        try
        {
            var f = Path.Combine(modPath, "enabled.txt");
            if (Directory.Exists(modPath) && !File.Exists(f))
            {
                File.WriteAllText(f, "");
                log($"Enabled {modName} (enabled.txt)");
            }
        }
        catch (Exception e) { log($"Could not enable {modName}: {e.Message}"); }
    }

    // ── Uninstall ──
    public void Uninstall(ModDef mod)
    {
        log($"=== Uninstalling {mod.name} ===");
        if (!manifest.Installed.TryGetValue(mod.repo, out var files))
        {
            log("Not installed by this tool.");
            return;
        }
        // Don't remove files another installed mod also owns.
        var others = manifest.Installed.Where(kv => kv.Key != mod.repo).SelectMany(kv => kv.Value)
                             .ToHashSet(StringComparer.OrdinalIgnoreCase);
        int n = 0;
        foreach (var rel in files.Where(f => !others.Contains(f)))
        {
            var p = Path.Combine(win64, rel);
            try { if (File.Exists(p)) { File.Delete(p); n++; } } catch (Exception e) { log($"Skip {rel}: {e.Message}"); }
        }
        foreach (var dir in Directory.Exists(ue4ss)
                     ? Directory.GetDirectories(ue4ss, "*", SearchOption.AllDirectories).OrderByDescending(d => d.Length)
                     : Enumerable.Empty<string>())
            try { if (!Directory.EnumerateFileSystemEntries(dir).Any()) Directory.Delete(dir); } catch { }

        manifest.Installed.Remove(mod.repo);
        SaveManifest();
        log($"Removed {n} file(s).");
    }

    static bool PythonAvailable()
    {
        foreach (var exe in new[] { "python", "py" })
        {
            try
            {
                using var p = Process.Start(new ProcessStartInfo(exe, "--version")
                { RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false, CreateNoWindow = true });
                p!.WaitForExit(3000);
                if (p.ExitCode == 0) return true;
            }
            catch { }
        }
        return false;
    }
}

// ───────────────────────── UI ─────────────────────────
class MainForm : Form
{
    readonly Config cfg;
    readonly TextBox pathBox = new() { Dock = DockStyle.Fill };
    readonly CheckedListBox list = new() { Dock = DockStyle.Fill, CheckOnClick = true, IntegralHeight = false };
    readonly TextBox logBox = new() { Dock = DockStyle.Fill, Multiline = true, ReadOnly = true, ScrollBars = ScrollBars.Vertical };
    readonly Label noteLbl = new() { Dock = DockStyle.Fill, AutoSize = false };
    readonly Button installBtn = new() { Text = "Install / Update", AutoSize = true };
    readonly Button uninstallBtn = new() { Text = "Uninstall", AutoSize = true };
    readonly Button ue4ssBtn = new() { Text = "Install / Repair UE4SS", AutoSize = true };
    readonly Button addBtn = new() { Text = "Add repo…", AutoSize = true };
    readonly Button launchBtn = new() { Text = "Launch game", AutoSize = true };
    readonly Button copyBtn = new() { Text = "Copy log", AutoSize = true };

    public MainForm()
    {
        Text = "Light Up The Town – Mod Injector";
        Width = 760; Height = 600; StartPosition = FormStartPosition.CenterScreen;

        cfg = LoadConfig();

        var root = new TableLayoutPanel { Dock = DockStyle.Fill, RowCount = 5, ColumnCount = 1, Padding = new Padding(10) };
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        root.RowStyles.Add(new RowStyle(SizeType.Percent, 35));
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        root.RowStyles.Add(new RowStyle(SizeType.Percent, 65));

        var pathRow = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 3, AutoSize = true };
        pathRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        pathRow.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
        pathRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        pathRow.Controls.Add(new Label { Text = "Game folder (…\\Binaries\\Win64):", AutoSize = true, Anchor = AnchorStyles.Left }, 0, 0);
        pathRow.Controls.Add(pathBox, 1, 0);
        var browse = new Button { Text = "Browse…", AutoSize = true };
        browse.Click += (_, _) =>
        {
            using var d = new FolderBrowserDialog { Description = "Select the Win64 folder of Light Up The Town" };
            if (d.ShowDialog() == DialogResult.OK) pathBox.Text = d.SelectedPath;
        };
        pathRow.Controls.Add(browse, 2, 0);

        list.SelectedIndexChanged += (_, _) => UpdateNote();
        var btns = new FlowLayoutPanel { Dock = DockStyle.Fill, AutoSize = true };
        btns.Controls.AddRange(new Control[] { installBtn, uninstallBtn, ue4ssBtn, addBtn, launchBtn, copyBtn });

        root.Controls.Add(pathRow, 0, 0);
        root.Controls.Add(list, 0, 1);
        root.Controls.Add(noteLbl, 0, 2);
        root.Controls.Add(btns, 0, 3);
        root.Controls.Add(logBox, 0, 4);
        Controls.Add(root);

        installBtn.Click += async (_, _) => await Run(install: true);
        uninstallBtn.Click += async (_, _) => await Run(install: false);
        ue4ssBtn.Click += async (_, _) => await RunUE4SS();
        copyBtn.Click += (_, _) => { if (logBox.TextLength > 0) Clipboard.SetText(logBox.Text); };
        addBtn.Click += (_, _) => AddRepo();
        launchBtn.Click += (_, _) =>
            Process.Start(new ProcessStartInfo($"steam://rungameid/{cfg.steamAppId}") { UseShellExecute = true });

        RefreshList();
        var found = GameLocator.FindWin64(cfg.gameFolderName);
        if (found != null) { pathBox.Text = found; Log("Found game: " + found); }
        else Log("Could not auto-detect the game. Use Browse… to pick the Win64 folder.");
        Log("Tip: run the game once after installing the loader so UE4SS generates its folders.");
    }

    static Config LoadConfig()
    {
        var opts = new JsonSerializerOptions { PropertyNameCaseInsensitive = true };
        // External mods.json next to the exe overrides the embedded one.
        var ext = Path.Combine(AppContext.BaseDirectory, "mods.json");
        string json;
        if (File.Exists(ext)) json = File.ReadAllText(ext);
        else
        {
            using var s = Assembly.GetExecutingAssembly().GetManifestResourceStream("mods.json")!;
            using var r = new StreamReader(s);
            json = r.ReadToEnd();
        }
        return JsonSerializer.Deserialize<Config>(json, opts)!;
    }

    void RefreshList()
    {
        list.Items.Clear();
        foreach (var m in cfg.mods) list.Items.Add(m.name, true);
    }

    void UpdateNote() =>
        noteLbl.Text = list.SelectedIndex >= 0
            ? $"{cfg.mods[list.SelectedIndex].repo}  –  {cfg.mods[list.SelectedIndex].note}"
            : "";

    static readonly string LogFile = Path.Combine(
        Path.GetDirectoryName(Environment.ProcessPath) ?? AppContext.BaseDirectory, "LuttInjector.log");

    void Log(string s)
    {
        if (InvokeRequired) { Invoke(() => Log(s)); return; }
        logBox.AppendText(s + Environment.NewLine);
        try { File.AppendAllText(LogFile, $"[{DateTime.Now:HH:mm:ss}] {s}{Environment.NewLine}"); } catch { }
    }

    void AddRepo()
    {
        var url = Prompt("GitHub repo (owner/repo or full URL):");
        if (string.IsNullOrWhiteSpace(url)) return;
        var m = Regex.Match(url, @"(?:github\.com/)?([\w.\-]+/[\w.\-]+?)(?:\.git)?/?$");
        if (!m.Success) { MessageBox.Show("Couldn't parse that repo."); return; }
        var repo = m.Groups[1].Value;
        cfg.mods.Add(new ModDef(repo.Split('/')[1].Replace('-', ' '), repo, "Custom repo"));
        RefreshList();
    }

    static string? Prompt(string text)
    {
        using var f = new Form { Width = 460, Height = 140, Text = "Add repo", StartPosition = FormStartPosition.CenterParent };
        var tb = new TextBox { Left = 10, Top = 35, Width = 420 };
        var ok = new Button { Text = "OK", Left = 355, Top = 65, DialogResult = DialogResult.OK };
        f.Controls.AddRange(new Control[] { new Label { Text = text, Left = 10, Top = 10, AutoSize = true }, tb, ok });
        f.AcceptButton = ok;
        return f.ShowDialog() == DialogResult.OK ? tb.Text : null;
    }

    async Task Run(bool install)
    {
        var win64 = pathBox.Text.Trim();
        if (!Directory.Exists(win64)) { MessageBox.Show("Pick a valid game Win64 folder first."); return; }
        if (Process.GetProcessesByName("LightUpTheTown-Win64-Shipping").Length > 0)
        { MessageBox.Show("Close the game before installing or removing mods."); return; }

        var selected = list.CheckedIndices.Cast<int>().Select(i => cfg.mods[i]).ToList();
        if (selected.Count == 0) { MessageBox.Show("Tick at least one mod."); return; }

        SetBusy(true);
        try
        {
            var inst = new Installer(win64, Log);
            if (install)
            {
                try { await inst.EnsureUE4SSAsync(force: false); }
                catch (Exception e) { Log($"ERROR (UE4SS): {e.Message}"); }
            }
            var ok = new List<string>(); var failed = new List<string>();
            foreach (var mod in selected)
            {
                try
                {
                    if (install) await inst.InstallAsync(mod, cfg.branch);
                    else inst.Uninstall(mod);
                    ok.Add(mod.name);
                }
                catch (Exception e) { Log($"ERROR ({mod.name}): {e.Message}"); failed.Add(mod.name); }
            }
            Log("----- Summary -----");
            foreach (var n in ok) Log("OK:     " + n);
            foreach (var n in failed) Log("FAILED: " + n);
            if (failed.Count > 0)
                MessageBox.Show("These did NOT install:\n\n" + string.Join("\n", failed) +
                                "\n\nSee the log window for the reason.", "Some mods failed");
        }
        finally { SetBusy(false); }
    }

    async Task RunUE4SS()
    {
        var win64 = pathBox.Text.Trim();
        if (!Directory.Exists(win64)) { MessageBox.Show("Pick a valid game Win64 folder first."); return; }
        if (Process.GetProcessesByName("LightUpTheTown-Win64-Shipping").Length > 0)
        { MessageBox.Show("Close the game first."); return; }
        SetBusy(true);
        try { await new Installer(win64, Log).EnsureUE4SSAsync(force: true); }
        catch (Exception e) { Log($"ERROR (UE4SS): {e.Message}"); }
        finally { SetBusy(false); }
    }

    void SetBusy(bool b)
    {
        installBtn.Enabled = uninstallBtn.Enabled = ue4ssBtn.Enabled = addBtn.Enabled = !b;
        UseWaitCursor = b;
    }
}
