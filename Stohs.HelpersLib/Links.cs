#region License Information (GPL v3)

/*
    ShareX - A program that allows you to take screenshots and share any file type
    Copyright (c) 2007-2026 ShareX Team

    This program is free software; you can redistribute it and/or
    modify it under the terms of the GNU General Public License
    as published by the Free Software Foundation; either version 2
    of the License, or (at your option) any later version.

    This program is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with this program; if not, write to the Free Software
    Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301, USA.

    Optionally you can also view the license at <http://www.gnu.org/licenses/>.
*/

#endregion License Information (GPL v3)

namespace Stohs.HelpersLib
{
    public static class Links
    {
        // Stohs project home. The callback endpoint intentionally stays on the upstream
        // ShareX domain because the built-in OAuth applications are registered there;
        // changing it would break the OAuth uploaders until Stohs has its own apps.
        public const string Website = "https://github.com/SCuong/Stohs";
        public const string Callback = "https://getsharex.com/callback/";
        public const string Changelog = Website + "/releases";
        public const string Donate = "https://getsharex.com/donate";
        public const string PrivacyPolicy = Website + "/blob/main/PRIVACY.md";

        // Inherited feature documentation is still maintained upstream. Keeping these
        // links working is better than pointing at documentation that does not exist yet.
        public const string ImageEffects = "https://getsharex.com/image-effects";
        public const string Actions = "https://getsharex.com/actions";
        private const string Docs = "https://getsharex.com/docs";
        public const string DocsCustomUploader = Docs + "/custom-uploader";
        public const string DocsKeybinds = Docs + "/keybinds";
        public const string DocsOCR = Docs + "/ocr";
        public const string DocsScrollingScreenshot = Docs + "/scrolling-screenshot";

        public const string GitHub = "https://github.com/SCuong/Stohs";
        public const string GitHubIssues = GitHub + "/issues";
        public const string Jaex = "https://github.com/Jaex";
        public const string McoreD = "https://github.com/McoreD";

        // Upstream community and store links are kept as attribution to the project
        // Stohs is derived from.
        public const string Discord = "https://discord.gg/ShareX";
        public const string X = "https://x.com/ShareX";
        public const string XFollow = "https://x.com/intent/follow?screen_name=ShareX";
        public const string Reddit = "https://www.reddit.com/r/ShareX";
        public const string Steam = "https://store.steampowered.com/app/400040/ShareX/";
        public const string MicrosoftStore = "https://apps.microsoft.com/detail/9nblggh4z1sp";
    }
}