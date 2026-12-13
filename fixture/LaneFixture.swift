import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let config = UISceneConfiguration(name: nil, sessionRole: session.role)
        config.delegateClass = SceneDelegate.self
        return config
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = LaneViewController()
        self.window = window
        window.makeKeyAndVisible()
    }
}

final class LaneViewController: UIViewController {
    private let buyer = CommandLine.arguments.drop(while: { $0 != "--scenario" }).dropFirst().first == "buyer"
    private var role: String { buyer ? "buyer" : "seller" }
    private var page: String { buyer ? "cart" : "inventory" }
    private let count = UILabel()
    private let result = UILabel()
    private var taps = 0

    override func viewDidLoad() {
        super.viewDidLoad()
        let color: UIColor = buyer ? .systemIndigo : .systemTeal
        view.backgroundColor = .systemBackground
        let title = UILabel()
        title.text = role.capitalized
        title.font = .preferredFont(forTextStyle: .largeTitle)
        count.font = .monospacedDigitSystemFont(ofSize: 20, weight: .medium)
        count.text = "Taps: 0"
        count.accessibilityIdentifier = role + ".count.0"
        result.font = .preferredFont(forTextStyle: .headline)
        result.textColor = color
        result.isHidden = true
        let button = UIButton(type: .system)
        button.configuration = .filled()
        button.tintColor = color
        button.setTitle("Open " + page, for: .normal)
        button.accessibilityIdentifier = role + ".open"
        button.addTarget(self, action: #selector(openPage), for: .touchUpInside)
        for (item, offset) in [(title as UIView, -150), (count, -80), (button, 0), (result, 90)] {
            item.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(item)
            item.centerXAnchor.constraint(equalTo: view.centerXAnchor).isActive = true
            item.centerYAnchor.constraint(equalTo: view.centerYAnchor, constant: CGFloat(offset)).isActive = true
        }
        button.widthAnchor.constraint(equalToConstant: 210).isActive = true
        button.heightAnchor.constraint(equalToConstant: 56).isActive = true
    }

    @objc private func openPage() {
        taps += 1
        count.text = "Taps: " + String(taps)
        count.accessibilityIdentifier = role + ".count." + String(taps)
        result.text = page.capitalized + " opened"
        result.accessibilityIdentifier = role + "." + page
        result.isHidden = false
    }
}
