// A small .NET program for tests/dotnet.rs. Built with the C# compiler that comes with Windows, so it is C# 5, and run
// by both the Framework and .NET. It says itself where its static fields are and how far into an object the others
// are, which is what Scry is compared with.
using System;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace Shop
{
    public struct Spot
    {
        public int X;
        public int Y;
    }

    public enum Mood : short
    {
        Calm,
        Angry = 7,
    }

    public class Unit
    {
        public int Health = 77;
    }

    public class Hero : Unit
    {
        public static int Gold = 1234;
        public static long Score = 5000000000L;
        public static string Title = "hero";
        public static Hero Current;
        public static Mood Temper = Mood.Angry;
        public const int Most = 99;
        public float Speed = 2.5f;
        public string Nick = "ab";
        public Spot At = new Spot { X = 11, Y = 22 };

        [MethodImpl(MethodImplOptions.NoInlining)]
        public int Spend(int how)
        {
            Gold -= how;
            return Gold;
        }

        [MethodImpl(MethodImplOptions.NoInlining)]
        public void Never()
        {
            Gold = 0;
        }
    }

    // Nothing uses it.
    public static class Later
    {
        public static int Value = 5;
    }

    public static unsafe class Program
    {
        [DllImport("kernel32.dll")]
        static extern UIntPtr VirtualAlloc(UIntPtr at, UIntPtr size, uint kind, uint protection);

        static ulong Where(TypedReference what)
        {
            return (ulong)*(UIntPtr*)&what;
        }

        static void Say(string kind, string name, ulong number)
        {
            Console.WriteLine(kind + " " + name + " " + number);
        }

        // Takes all that is left below 2 GB, so that what comes after is above, where the upper bit of an address is set.
        static void FillLow()
        {
            for (ulong size = 1 << 28; size >= 1 << 16; size >>= 1)
            {
                while (true)
                {
                    var got = VirtualAlloc(UIntPtr.Zero, new UIntPtr(size), 0x2000, 1);
                    if (got == UIntPtr.Zero || (ulong)got >= 0x80000000UL) break;
                }
            }
        }

        // Its own method, so that the other file is only loaded when this runs.
        [MethodImpl(MethodImplOptions.NoInlining)]
        static void UseFar()
        {
            Far.Away.Bump();
            Say("static", "Far.Away.Value", Where(__makeref(Far.Away.Value)));
        }

        public static void Main()
        {
            if (IntPtr.Size == 4) FillLow();
            var hero = new Hero();
            Hero.Current = hero;
            hero.Spend(0);
            UseFar();
            Say("static", "Hero.Gold", Where(__makeref(Hero.Gold)));
            Say("static", "Hero.Score", Where(__makeref(Hero.Score)));
            Say("static", "Hero.Title", Where(__makeref(Hero.Title)));
            Say("static", "Hero.Current", Where(__makeref(Hero.Current)));
            Say("static", "Hero.Temper", Where(__makeref(Hero.Temper)));
            // Nothing is made in between, so the object does not move.
            TypedReference self = __makeref(hero);
            ulong at = (ulong)**(UIntPtr**)&self;
            Say("offset", "Health", Where(__makeref(hero.Health)) - at);
            Say("offset", "Speed", Where(__makeref(hero.Speed)) - at);
            Say("offset", "Nick", Where(__makeref(hero.Nick)) - at);
            Say("offset", "At.Y", Where(__makeref(hero.At.Y)) - at);
            Console.WriteLine("ready");
            // At a line from the test, a method runs for the first time.
            Console.ReadLine();
            Hero.Current.Never();
            Console.WriteLine("done");
            // Ends when the test lets go of it.
            Console.ReadLine();
        }
    }
}
