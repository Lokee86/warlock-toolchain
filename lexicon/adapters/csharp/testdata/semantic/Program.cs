using System;
using System.Threading.Tasks;

namespace SemanticSample;

internal static class Program
{
    private static async Task<int> Main()
    {
        try
        {
            await Task.Delay(1);
        }
        catch
        {
        }
        Console.WriteLine("continuing");
        try
        {
            await Task.Delay(1);
        }
        catch (Exception)
        {
            throw;
        }
        try
        {
            await Task.Delay(1);
        }
        catch (Exception error)
        {
            Console.Error.WriteLine(error.Message);
        }
        await DoWorkAsync();
        _ = DoWorkAsync();
        DoWorkAsync();
        LoadAsync().ContinueWith(t => Process(t));
        return 0;
    }

    private static async Task DoWorkAsync()
    {
        await Task.Delay(1);
    }

    private static async Task<int> LoadAsync()
    {
        await Task.Delay(1);
        return 1;
    }

    private static void Process(Task<int> task)
    {
    }
}
