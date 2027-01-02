using Microsoft.Build.Locator;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.MSBuild;

internal static class MsBuildDiscovery
{
    internal static async Task<RepositoryModel?> TryLoadAsync(
        string root,
        CancellationToken cancellationToken)
    {
        var projectFiles = ProjectFiles.Discover(root);
        if (projectFiles.Count == 0 || !TryRegisterMsBuild())
        {
            return null;
        }

        var properties = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            ["AlwaysCompileMarkupFilesInSeparateDomain"] = "false",
            ["BuildProjectReferences"] = "false",
            ["DesignTimeBuild"] = "true",
            ["ProvideCommandLineArgs"] = "true",
            ["SkipCompilerExecution"] = "true",
        };
        var targetFramework = ProjectFiles.SelectTargetFramework(projectFiles);
        if (!string.IsNullOrWhiteSpace(targetFramework))
        {
            properties["TargetFramework"] = targetFramework;
        }

        if (RepositoryPaths.IsInside(root, Path.GetTempPath()))
        {
            throw new InvalidOperationException("MSBuild requires a temporary directory outside the repository");
        }
        var staging = Directory.CreateTempSubdirectory("lexicon-csharp-").FullName;
        try
        {
            var targets = Path.Combine(staging, "Lexicon.DesignTime.targets");
            File.WriteAllText(targets, DesignTimeOutputs);
            properties["CustomBeforeMicrosoftCSharpTargets"] = targets;
            return await LoadWorkspaceAsync(
                root, projectFiles, properties, targetFramework, staging, cancellationToken);
        }
        finally
        {
            try
            {
                Directory.Delete(staging, recursive: true);
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                Console.Error.WriteLine($"warning: could not remove temporary MSBuild files: {error.Message}");
            }
        }
    }

    // Run before Common targets compute their output file names. Preserve
    // BaseIntermediateOutputPath and MSBuildProjectExtensionsPath so NuGet
    // still loads the project's restored props, targets and project.assets.json.
    // Keep generated compiler inputs available to Roslyn in a distinct folder
    // for each project and build configuration, including project references.
    private const string DesignTimeOutputs = """
        <Project>
          <Import Project="$(MSBuildExtensionsPath)/v$(MSBuildToolsVersion)/Custom.Before.Microsoft.CSharp.targets"
                  Condition="Exists('$(MSBuildExtensionsPath)/v$(MSBuildToolsVersion)/Custom.Before.Microsoft.CSharp.targets')" />
          <PropertyGroup>
            <_LexiconProjectKey>$([MSBuild]::StableStringHash($(MSBuildProjectFullPath)).ToString("X8"))</_LexiconProjectKey>
            <_LexiconConfigurationKey>$([MSBuild]::StableStringHash('$(Configuration)|$(Platform)|$(TargetFramework)|$(RuntimeIdentifier)').ToString("X8"))</_LexiconConfigurationKey>
            <_LexiconBuildPath>$(MSBuildThisFileDirectory)$(_LexiconProjectKey)/$(_LexiconConfigurationKey)/</_LexiconBuildPath>
            <IntermediateOutputPath>$(_LexiconBuildPath)obj/</IntermediateOutputPath>
            <OutDir>$(_LexiconBuildPath)bin/</OutDir>
            <GeneratedAssemblyInfoFile Condition="'$(GeneratedAssemblyInfoFile)' != ''">$(IntermediateOutputPath)$([System.IO.Path]::GetFileName($(GeneratedAssemblyInfoFile)))</GeneratedAssemblyInfoFile>
            <TargetFrameworkMonikerAssemblyAttributesPath Condition="'$(TargetFrameworkMonikerAssemblyAttributesPath)' != ''">$(IntermediateOutputPath)$([System.IO.Path]::GetFileName($(TargetFrameworkMonikerAssemblyAttributesPath)))</TargetFrameworkMonikerAssemblyAttributesPath>
            <GeneratedGlobalUsingsFile Condition="'$(GeneratedGlobalUsingsFile)' != ''">$(IntermediateOutputPath)$([System.IO.Path]::GetFileName($(GeneratedGlobalUsingsFile)))</GeneratedGlobalUsingsFile>
            <GeneratedMSBuildEditorConfigFile Condition="'$(GeneratedMSBuildEditorConfigFile)' != ''">$(IntermediateOutputPath)$([System.IO.Path]::GetFileName($(GeneratedMSBuildEditorConfigFile)))</GeneratedMSBuildEditorConfigFile>
            <ProjectAssetsCacheFile Condition="'$(ProjectAssetsCacheFile)' != ''">$(IntermediateOutputPath)$([System.IO.Path]::GetFileName($(ProjectAssetsCacheFile)))</ProjectAssetsCacheFile>
          </PropertyGroup>
        </Project>
        """;

    private static async Task<RepositoryModel> LoadWorkspaceAsync(
        string root,
        IReadOnlyList<string> projectFiles,
        Dictionary<string, string> properties,
        string? targetFramework,
        string staging,
        CancellationToken cancellationToken)
    {
        var diagnostics = new List<string>();
        using var workspace = MSBuildWorkspace.Create(properties);
        workspace.SkipUnrecognizedProjects = true;
        workspace.WorkspaceFailed += (_, eventArgs) => diagnostics.Add(eventArgs.Diagnostic.Message);

        foreach (var projectPath in projectFiles)
        {
            if (workspace.CurrentSolution.Projects.Any(project =>
                    project.FilePath is not null && string.Equals(
                        RepositoryPaths.FullPath(project.FilePath), projectPath, StringComparison.OrdinalIgnoreCase)))
            {
                continue;
            }
            try
            {
                await workspace.OpenProjectAsync(projectPath, cancellationToken: cancellationToken);
            }
            catch (Exception error) when (error is ArgumentException or InvalidOperationException or IOException)
            {
                diagnostics.Add($"{Facts.NormalizePath(Path.GetRelativePath(root, projectPath))}: {error.Message}");
            }
        }

        // Filter the solution before compilation so a tracked caller cannot
        // resolve a symbol in an explicitly included tool or referenced project.
        var solution = WithoutExcludedInputs(workspace.CurrentSolution, root);
        var documents = new Dictionary<string, SourceDocument>(StringComparer.Ordinal);
        var loadedProjects = 0;
        foreach (var project in solution.Projects
                     .Where(project => project.Language == LanguageNames.CSharp)
                     .OrderBy(project => project.FilePath, StringComparer.OrdinalIgnoreCase)
                     .ThenBy(project => project.Name, StringComparer.Ordinal))
        {
            if (await project.GetCompilationAsync(cancellationToken) is not CSharpCompilation compilation)
            {
                diagnostics.Add($"{project.Name}: C# compilation was unavailable");
                continue;
            }
            loadedProjects++;
            foreach (var document in project.Documents.OrderBy(document => document.FilePath, StringComparer.OrdinalIgnoreCase))
            {
                var filePath = document.FilePath;
                if (string.IsNullOrWhiteSpace(filePath))
                {
                    continue;
                }
                var absolutePath = RepositoryPaths.FullPath(filePath);
                if (!File.Exists(absolutePath) ||
                    !RepositoryPaths.IsInside(root, absolutePath) ||
                    Discovery.IsIgnoredPath(root, absolutePath))
                {
                    continue;
                }
                var tree = await document.GetSyntaxTreeAsync(cancellationToken);
                if (tree is null)
                {
                    continue;
                }
                var relativePath = Facts.NormalizePath(Path.GetRelativePath(root, absolutePath));
                var candidate = new SourceDocument(
                    absolutePath,
                    File.ReadAllBytes(absolutePath),
                    compilation,
                    relativePath,
                    tree);
                documents.TryAdd(relativePath, candidate);
            }
        }

        if (documents.Count == 0)
        {
            var detail = diagnostics.Count == 0
                ? "no workspace diagnostics were reported"
                : string.Join(" | ", diagnostics.Take(8));
            throw new InvalidOperationException($"MSBuild loaded no repository documents: {detail}");
        }
        var normalizedDiagnostics = diagnostics
            .Select(message => NormalizeDiagnostic(root, staging, message))
            .OrderBy(message => message, StringComparer.Ordinal)
            .Distinct(StringComparer.Ordinal)
            .ToArray();
        return new RepositoryModel(
            documents.Values.OrderBy(document => document.RelativePath, StringComparer.Ordinal).ToArray(),
            loadedProjects,
            0,
            "msbuild",
            loadedProjects,
            root,
            targetFramework,
            normalizedDiagnostics);
    }

    private static Solution WithoutExcludedInputs(Solution original, string root)
    {
        var solution = original;
        foreach (var project in original.Projects)
        {
            if (Discovery.IsExcludedInput(root, project.FilePath))
            {
                solution = solution.RemoveProject(project.Id);
                continue;
            }
            foreach (var document in project.Documents.Where(doc => Discovery.IsExcludedInput(root, doc.FilePath)))
            {
                solution = solution.RemoveDocument(document.Id);
            }
        }
        return solution;
    }

    private static bool TryRegisterMsBuild()
    {
        if (MSBuildLocator.IsRegistered)
        {
            return true;
        }

        foreach (var root in DotnetRoots())
        {
            var sdkRoot = Path.Combine(root, "sdk");
            if (!Directory.Exists(sdkRoot))
            {
                continue;
            }
            var sdk = Directory.EnumerateDirectories(sdkRoot)
                .Where(path => File.Exists(Path.Combine(path, "MSBuild.dll")))
                .OrderByDescending(path => SdkVersion(path))
                .ThenByDescending(path => Path.GetFileName(path), StringComparer.OrdinalIgnoreCase)
                .FirstOrDefault();
            if (sdk is not null)
            {
                MSBuildLocator.RegisterMSBuildPath(sdk);
                return true;
            }
        }

        var instance = MSBuildLocator.QueryVisualStudioInstances()
            .OrderByDescending(candidate => candidate.Version)
            .FirstOrDefault();
        if (instance is null)
        {
            return false;
        }
        MSBuildLocator.RegisterInstance(instance);
        return true;
    }

    private static Version SdkVersion(string path)
    {
        return Version.TryParse(Path.GetFileName(path), out var version)
            ? version
            : new Version(0, 0);
    }

    private static string NormalizeDiagnostic(string root, string staging, string message)
    {
        var normalizedRoot = Path.GetFullPath(root)
            .TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
        var result = message
            .Replace(normalizedRoot + Path.DirectorySeparatorChar, string.Empty, StringComparison.OrdinalIgnoreCase)
            .Replace(normalizedRoot + Path.AltDirectorySeparatorChar, string.Empty, StringComparison.OrdinalIgnoreCase)
            .Replace(normalizedRoot, ".", StringComparison.OrdinalIgnoreCase);
        return Facts.NormalizePath(result)
            .Replace(Facts.NormalizePath(staging), "<msbuild-intermediate>", StringComparison.OrdinalIgnoreCase);
    }

    private static IEnumerable<string> DotnetRoots()
    {
        var configured = Environment.GetEnvironmentVariable("DOTNET_ROOT");
        if (!string.IsNullOrWhiteSpace(configured))
        {
            yield return configured;
        }
        var executable = Environment.GetEnvironmentVariable("LEXICON_DOTNET");
        if (!string.IsNullOrWhiteSpace(executable))
        {
            var parent = Path.GetDirectoryName(executable);
            if (!string.IsNullOrWhiteSpace(parent))
            {
                yield return parent;
            }
        }
        yield return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "dotnet");
        yield return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".dotnet");
    }

}
